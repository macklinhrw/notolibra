# Keymaps: a Vim mode and a regular mode for every action

2026-11-03. This is a research and design study; no code was changed. It is for Macklin's review, and every question in §6 was decided on 2026-11-03. The full current-binding table is in [keymaps-inventory.md](keymaps-inventory.md).

**Scope.** It covers every action that has a key in the native app today, plus the actions that have none. Two complete keymaps are proposed:
- a **Vim mode**: modal (normal, insert and visual, with a leader key), modelled on Neovim distributions and tiling window managers;
- a **regular mode**: no modes, built on macOS conventions and the habits of VS Code, Zed, Obsidian and the browsers.

Layout geometry is out of scope; [hyprland-pane-layout.md](hyprland-pane-layout.md) covers it.

**Method.** Each source's default configuration was read from its own repository at a pinned commit, or from the vendor's documentation. Claims about popularity are labelled as such. They are measured by GitHub stars, retrieved on 2026-11-03 with `gh api repos/<repo>`, and by a sample of the top-starred i3 and sway dotfiles. This is weaker evidence than a default configuration. Everything is behaviour reference only: no configuration or code was copied, and the temporary clones under `/tmp` were deleted afterwards.

## Pinned revisions

| Source | Revision (commit date) | Stars |
|---|---|---:|
| This repo (inventory) | `e2df2bf5` + working tree of 2026-11-03 | — |
| i3 | [`8a97b0f`](https://github.com/i3/i3/tree/8a97b0feaf1aefc1a3a9828c29df8d540344f741) (2026-11-01) | 10.6k |
| sway | [`1652c54`](https://github.com/swaywm/sway/tree/1652c54b73f67df17b7b4ab0b0f7048204aa8104) (2026-09-21) | 17.5k |
| Hyprland | [`e93501d`](https://github.com/hyprwm/Hyprland/tree/e93501dd1bfeabf6206cdaebd853008d47a7dcc1) (2026-11-02) | 40.2k |
| Omarchy | [`ae64a4b`](https://github.com/basecamp/omarchy/tree/ae64a4be796239a86f40de4b3cc5bd7f43866296) (2026-11-03) | 46.2k |
| ML4W dotfiles | [`1a3b779`](https://github.com/mylinuxforwork/dotfiles/tree/1a3b7794738bae6394b226de4adb2426568038a6) (2026-11-03) | 5.1k |
| JaKooLit Hyprland-Dots | [`c093e83`](https://github.com/JaKooLit/Hyprland-Dots/tree/c093e836764d62346390ba307c9163ca11d0229b) (2026-02-23) | 3.6k |
| end-4 dots-hyprland | [`2f2a376`](https://github.com/end-4/dots-hyprland/tree/2f2a376fdb2ad738bf55f693dd0b474b64bb0ab8) (2026-10-11) | 16.5k |
| i3/sway dotfile sample | [dikiaap `ef6e4bd`](https://github.com/dikiaap/dotfiles/tree/ef6e4bdee7ddb17631911b1530398bbfa7423a52), [avivace `0ff0dc8`](https://github.com/avivace/dotfiles/tree/0ff0dc866163db6939089440b863b58323157298), [denisse-dev `36e93de`](https://github.com/denisse-dev/dotfiles/tree/36e93decd24b01d12844e0f00fe3fd093196285d) | 1.5k, 0.8k, 1.2k |
| AeroSpace | [`78346bc`](https://github.com/nikitabobko/AeroSpace/tree/78346bcd5f450e5e2e052969b910c27737e3fbb8) (2026-11-02) | 23.7k |
| yabai, skhd | [`dd84572`](https://github.com/koekeishiya/yabai/tree/dd845723416f5fe92af49fad5ebab00369e07edd), [`a7105d5`](https://github.com/koekeishiya/skhd/tree/a7105d5b3db6b25d01c0ded79a25536ab284b34f) | 29.8k, 8.2k |
| Amethyst | [`d7b442f`](https://github.com/ianyh/Amethyst/tree/d7b442fc65a1dc87ce71c1ee1ceddb254956665d) (2026-11-01) | 16.3k |
| Rectangle | [`39466ae`](https://github.com/rxhanson/Rectangle/tree/39466aea1a6c942eb3bbdd4a7b5d6da8662106f5) (2026-10-28) | 30.2k |
| tmux | [`a73616d`](https://github.com/tmux/tmux/tree/a73616d781f2af13085691c741cfb0780d365328) (2026-10-30) | 50.1k |
| Zellij | [`250d1b2`](https://github.com/zellij-org/zellij/tree/250d1b2a26f9508bdd3542eb42a7da09d4721aed) (2026-11-03) | 35.9k |
| WezTerm | [`e68a8ec`](https://github.com/wez/wezterm/tree/e68a8ec27727fbbda15e07f0a0737cd5e16481f6) (2026-10-26) | 29.4k |
| kitty | [`bb1aca6`](https://github.com/kovidgoyal/kitty/tree/bb1aca6f279f1a5cfa3edd765a71650fe91b6472) (2026-11-03) | 35.5k |
| Ghostty | [`060ff6b`](https://github.com/ghostty-org/ghostty/tree/060ff6b52dcfde52112a8376c6cf3e26f4161edf) (2026-11-03) | — |
| Neovim | [`8ffe7eb`](https://github.com/neovim/neovim/tree/8ffe7eb21c1159abb3384418aeb60c6f5a5d9907) (2026-11-03) | — |
| LazyVim | [`301a3f7`](https://github.com/LazyVim/LazyVim/tree/301a3f71007c4aa5da5dab82f1a7a08389091224) (2026-10-28) | 27.8k |
| kickstart.nvim | [`8e35dbe`](https://github.com/nvim-lua/kickstart.nvim/tree/8e35dbedb7966e3a95e1f26f9fc1179ab6c68db4) (2026-10-03) | 31.6k |
| AstroNvim | [`fc95d5d`](https://github.com/AstroNvim/AstroNvim/tree/fc95d5d331b897b1c6b46cbfa4e0251d8d9be6b7) (2026-10-16) | 14.5k |
| NvChad | [`87d6a41`](https://github.com/NvChad/NvChad/tree/87d6a41ec07ab995de912a892749b6b4805ad2b3) (2026-10-25) | 28.5k |
| LunarVim | [`aa51c20`](https://github.com/LunarVim/LunarVim/tree/aa51c20f3404cb482e9c6fd6e5e4a4bf5b1612aa) (2025-06-05; no commits since) | 19.3k |
| Doom Emacs modules | [`42a0479`](https://github.com/doomemacs/modules/tree/42a04791696482ad0b174602afd2c0be26ccff50) (2026-10-02) | 22.8k (doomemacs) |
| Spacemacs | [`a5b5962`](https://github.com/syl20bnr/spacemacs/tree/a5b59628955046b9c7e9895609851545b3cc70f7) (2026-11-02) | 24.6k |
| which-key.nvim, mini.nvim | [`3aab214`](https://github.com/folke/which-key.nvim/tree/3aab2147e74890957785941f0c1ad87d0a44c15a), [`6d5a29e`](https://github.com/echasnovski/mini.nvim/tree/6d5a29e86a7352739506c28e0bc50fe214b5216f) | 7.3k, — |
| Zed | [`d36a706`](https://github.com/zed-industries/zed/tree/d36a70661471ec64dce230798121d554930d5c60) (2026-11-03) | 92.6k |
| VSCodeVim | [`28f0275`](https://github.com/VSCodeVim/Vim/tree/28f027545526363b1c0c577b71a3e175c3285123) (2026-10-03) | 15.2k |
| VS Code default keys (vscode-docs build) | [`5853196`](https://github.com/microsoft/vscode-docs/tree/5853196257872897faaabfb530ed83923878eb81) (2026-11-03) | — |
| Helix | [`ba40e54`](https://github.com/helix-editor/helix/tree/ba40e547426b0f9896c8bdc699a4ab11f2b37dbc) (2026-09-29) | 46.8k |
| Obsidian help, obsidian-vimrc-support | [`3b2c579`](https://github.com/obsidianmd/obsidian-help/tree/3b2c579d4bb7ceb878809ca4e6e89a94e18ae69b), [`1ff5d97`](https://github.com/esm7/obsidian-vimrc-support/tree/1ff5d97afcf3161f202aa460697233d550f6aa3f) | —, 1.5k |
| Logseq | [`25b5ecf`](https://github.com/logseq/logseq/tree/25b5ecf9cceb0f0939925f63d0a834b159bc8766) (2026-11-03) | 45.5k |
| Vimium, Tridactyl, qutebrowser | [`5aa2961`](https://github.com/philc/vimium/tree/5aa29614bf1dce05e0d316f8c38722e17f9b38c3), [`a296f07`](https://github.com/tridactyl/tridactyl/tree/a296f0728d10f9a67a38555f38b85a1d4b726021), [`9f6e299`](https://github.com/qutebrowser/qutebrowser/tree/9f6e299812611d2d5f5b52e698b443898d90815f) | 27.1k, 6.4k, 11.7k |
| zathura | [`6889036`](https://github.com/pwmt/zathura/tree/6889036e71c76fa49b0cebc074ecf85991e995d1) | — |
| Apple, Google pages | retrieved 2026-11-03 (HIG via its JSON data endpoint) | — |

The Arc help centre's shortcut article (`resources.arc.net/hc/en-us/articles/20595231349911`) now returns 404, and only release notes remain. Arc is therefore cited only for one release-note statement.

---

## 1. Summary of recommendations

1. **One shared ⌘ layer, used by both modes.** Every ⌘ shortcut means the same in Vim mode and in regular mode. Vim mode only adds modal keys on top: unmodified letters, ⌃W, ⌃hjkl and the leader. Zed does exactly this on macOS: its vim keymap leaves `cmd-*` alone, and its docs list only the Linux and Windows `ctrl-*` collisions ([vim.md](https://github.com/zed-industries/zed/blob/d36a70661471ec64dce230798121d554930d5c60/docs/src/vim.md)). So ⌘K, ⌘T, ⌘W, ⌘1–9 and ⌘[ ⌘] work in either mode, and switching modes never strands muscle memory.
2. **Vim mode covers the whole app, not only text.** Every pane that isn't taking typed text gets a Vim-normal layer: browser, PDF, EPUB, graph, Files, Outline, Calendar, Feeds and the launcher. Zed is the precedent and is also gpui. Its context `VimControl && !menu || !Editor && !Terminal` puts the ⌃W window commands and `space f` / `space /` in every non-editor, non-terminal pane ([vim.json L930–1010](https://github.com/zed-industries/zed/blob/d36a70661471ec64dce230798121d554930d5c60/assets/keymaps/vim.json#L930-L1010)). Text in notes, chat and code gets real Vim modes. Pickers and dialogs stay insert-only, as Zed's `Picker > Editor` does.
3. **The leader is Space, with `\` as an alternative.** All five Neovim distributions studied set `mapleader = " "`. Spacemacs and Doom use SPC, Helix has a Space mode, and Zed binds `space f` in non-editor panes. `\` is Vim's own default leader, VSCodeVim's and LazyVim's localleader. It works everywhere, including the canvases and media views where Space already means pan, play or focus. Group letters follow LazyVim, the strongest consensus (§3.5): `f` find, `b` tabs, `w` panes, `s` search, `u` toggles, `q` quit, `c` code, `a` AI, `x` diagnostics, `<tab>` workspaces, `e` Files.
4. **Pane commands come in three equivalent forms in Vim mode:**
   - Vim's own ⌃W prefix (Vim, Neovim, Zed, Helix and obsidian-vimrc all agree);
   - ⌃h ⌃j ⌃k ⌃l for direct focus (LazyVim, kickstart, AstroNvim, NvChad and LunarVim, five out of five);
   - `<leader>w`, which LazyVim proxies to ⌃W.

   None of these keys is used by macOS window managers' defaults: AeroSpace and yabai use ⌥, Amethyst ⌥⇧, Rectangle ⌃⌥ or ⌘⌥, and macOS ⌃arrows and Fn-⌃.
5. **Regular-mode pane keys follow Ghostty and iTerm2's macOS conventions, not a WM's:**
   - ⌥⌘ + arrows focus (Ghostty `goto_split`);
   - ⌃⌘ + arrows resize, and ⌃⌘= equalizes (Ghostty);
   - ⌥⇧⌘ + arrows swap (the "add ⇧ to move" pattern of i3, sway, Hyprland and AeroSpace);
   - ⌘\ and ⇧⌘\ split right and down (VS Code, Zed).

   ⌘K chords are impossible, since ⌘K opens the palette at once, so VS Code's `⌘K ⌘←` form is out.
6. **Fix the A-level conflicts in the current bindings first.** These are regressions anyone will hit (inventory §5):
   - ⇧⌘\ Split down and ⇧⌘K Open tabs are shadowed in Code. Move Jump to bracket to ⌃M (Zed, JetBrains) and Delete lines to ⌃⇧K (Sublime Text's macOS key, not verified in this session).
   - ⌘K is shadowed in the terminal.
   - Keyboard history works only in notes and PDFs. ⌘[ ⌘] should work in every pane that has history, with ⌃− and ⌃⇧− as aliases in Code (VS Code, Zed).
   - The browser has no keys for reload, address bar, find in page or zoom.
   - Notes have no ⌘B or ⌘I.
   - ⌃↑ and ⌃↓ in notes are swallowed by Mission Control.
7. **Vim mode keeps Escape modal, but never steals it from the page or shell when the app has nothing pending.** In the browser, Esc leaves insert mode or cancels hints and find. Otherwise it goes to the page, which keeps the Zen-mode contract that "Escape stays the page's". ⇧Esc always sends Esc to the page (qutebrowser). The terminal is always in insert. ⌃\ ⌃N opens a terminal-normal scrollback mode (Neovim). Pane keys work there through the ⌘ layer, because ⌃hjkl belong to the shell.
8. **Browser Vim keys follow Vimium**, the most-starred of the three extensions at 27k. Where the three agree, they're adopted: `f` hints, `H`/`L` history, `yy` copy URL, `/` find, `gi` focus input. Where they disagree on direction or meaning (J/K tabs, `d`), the choice is explicit. A `ym` key copies a Markdown link (Tridactyl), which suits a notes app.
9. **Readers take zathura's Vim keys**: J/K page, ⌃D/⌃U, `s` fit width, Tab for the outline, ⌃O/⌃I history and ⌃R recolor.
10. **Make keys data.** Today shortcut text is typed by hand in tooltips and in Settings → Hotkeys, which lists 13 of 390 bindings. Each applet should register its actions with both modes' keys in one registry. Menus, tooltips, the palette, a which-key popup and Hotkeys would all read from it, as the Artboard's registry already does. If Macklin wants editable keymaps, the file should copy Zed's `keymap.json` shape (`context` + `bindings`), because AGENTS.md asks for familiar formats.

---

## 2. Current state

Details and file:line references are in [keymaps-inventory.md](keymaps-inventory.md). In brief:

- **390 keymap bindings in 32 files.** Code has 128, notes 81, tool panes (Files, Outline, Calendar, Graph, Launcher) 56, panes and tabs 37, chat 26, search 22, PDF 17 and browser 9. Another 70-odd keys are read directly by handlers: the terminal, browser, EPUB, graph, feeds, Learn, Drawing, Library, tasks and ribbon. Artboard has a 66-action registry in PureRef's style.
- **Only 19 bindings are global.** They are ⌘, ⌘Q, ⌘K, ⇧⌘K, ⌘L, ⇧⌘H, ⇧⌘O, ⌃⌘Z, ⌃⌥E, ⌃⌥Q and ⌃1–⌃9. The pane and tab layer (`PaneWorkspace`) has 24, plus the ⌘[ ⌘] interceptor.
- **No mode system and no key sequences exist yet**, but the dispatcher supports both. `vendor/gpui-fast`'s `KeyBinding::load` parses `"ctrl-w h"`-style sequences with a 1 s pending timeout, and contexts nest and win by depth, as in Zed.
- **Directional pane commands have no keys.** Focus, swap, move and resize by direction exist only in menus and in layout mode. F6 and ⇧F6 cycle panes in order.
- **Domains already show their own conventions.** Notes and Code follow Cocoa and VS Code. Chat follows T3 Code. Artboard follows PureRef and Drawing follows tldraw (single-letter tools). Feeds already use single-letter j/k/s/m keys in the style of Google Reader.

The largest conflicts, by severity:

| # | Keys | Problem |
|---|---|---|
| 1 | ⇧⌘\\ | Split down is dead in Code: Jump to bracket shadows it. |
| 2 | ⇧⌘K | Open tabs is dead in Code: Delete lines shadows it. |
| 3 | ⌘K | The palette is dead in the terminal: Clear shadows it. |
| 4 | ⌘[ ⌘] | Back and forward work only in notes and PDFs. Code uses them for indent. Browser, EPUB and chat have no history keys. |
| 5 | ⌘L ⌘R ⌘F ⌘± | In a page these do nothing like a browser. ⌘L attaches to chat, and there's no reload, address bar, find or zoom key. |
| 6 | ⌃↑ ⌃↓ | Note page up and down, taken by Mission Control first. |
| 7 | ⌘B ⌘I | Missing in notes. |
| 8 | ⇧⌘T | Insert template, where everyone else reopens a closed tab. |
| 9–10 | ⌃1–9, ⌃⌥E/Q | ⌃1–9 collides with Mission Control's Desktop N when enabled, and steals ⌃digits from the shell. ⌃⌥E/Q collides with Rectangle's recommended preset. |
| 11 | ⇧⌘[ ⇧⌘] | Previous and next chat; elsewhere these are previous and next tab. |
| 20 | ⌥+letter | Code, Artboard and Drawing bind ⌥-letters, which AeroSpace's default config takes in full. |

---

## 3. Research findings

### 3.1 Tiling window managers (Linux)

| | i3 default | sway default | Hyprland example | Omarchy | ML4W | JaKooLit | end-4 |
|---|---|---|---|---|---|---|---|
| Modifier | `Mod1` = Alt (the wizard offers Alt or Win) | `Mod4` = Super | `SUPER` | SUPER | SUPER | SUPER | SUPER |
| Focus | `$mod+j k l ;` and arrows | `$mod+h j k l` and arrows | `$mod+arrows` | `SUPER+arrows` | `SUPER+arrows` | (arrows, file not shown) | `SUPER+arrows` and `[ ]` |
| Move or swap | `$mod+Shift+j k l ;` | `$mod+Shift+h j k l` | — | `SUPER+SHIFT+arrows` swap | `SUPER+ALT+arrows` swap | — | `SUPER+SHIFT+arrows` move |
| Resize | mode `$mod+r`, then hjkl/arrows, Esc/↵ leave | mode `$mod+r` | mouse | `SUPER+−/=` (code:20/21) | `SUPER+SHIFT+arrows` | — | — |
| Split | `$mod+h` horizontal, `$mod+v` vertical | `$mod+b` / `$mod+v` | `$mod+J` toggle split | `SUPER+J` toggle split | `SUPER+J` | `SUPER+SHIFT+I` | — |
| Float | `$mod+Shift+space` | same | `$mod+V` | `SUPER+T` | `SUPER+T` | `SUPER+SPACE` | `SUPER+ALT+Space` |
| Fullscreen | `$mod+f` | `$mod+f` | — | `SUPER+F` (CTRL+F tiled) | `SUPER+F`, `M` maximize | `SUPER+SHIFT+F` | `SUPER+F`, `D` maximize |
| Workspace N | `$mod+1…0` | same | `$mod+1…0` | `SUPER+1…` | same | — | same |
| Move to workspace N | `$mod+Shift+1…0` | same | `$mod+SHIFT+1…` | `SUPER+SHIFT+…` (+ALT silent) | same | — | — |
| Next/previous workspace | — | — | mouse wheel | `SUPER+TAB` / `SHIFT+TAB` | — | — | `CTRL+SUPER+…` |
| Launcher | `$mod+d` dmenu | `$mod+d` | `$mod+R` | `SUPER+SPACE` menu, `ALT+SPACE` apps | `SUPER+CTRL+RETURN` | `SUPER+D` rofi | `SUPER` tap |
| Close | `$mod+Shift+q` | same | `$mod+C` | `SUPER+W` and `Q` | `SUPER+Q` | `SUPER+Q` | `SUPER+Q` |
| Terminal | `$mod+Return` | same | `$mod+Q` | `SUPER+RETURN` | `SUPER+RETURN` | `SUPER+Return` | `SUPER+Return` |
| Scratchpad | `$mod+minus` | same | `$mod+S` | `SUPER+S` | `SUPER+S` | — | — |
| Key help | — | — | — | `SUPER+K` | `SUPER+CTRL+K` | `SUPER+H`, `SHIFT+K` | `SUPER+/` |

Sources: [i3 etc/config](https://github.com/i3/i3/blob/8a97b0feaf1aefc1a3a9828c29df8d540344f741/etc/config) (L12 `$mod Mod1`, L46–49 `j k l semicolon`, L59–198); [sway config.in](https://github.com/swaywm/sway/blob/1652c54b73f67df17b7b4ab0b0f7048204aa8104/config.in) (L10–15, L68–196); [Hyprland example/hyprland.lua L262–302](https://github.com/hyprwm/Hyprland/blob/e93501dd1bfeabf6206cdaebd853008d47a7dcc1/example/hyprland.lua#L262-L302) (Hyprland's example config is now Lua); [Omarchy tiling.lua](https://github.com/basecamp/omarchy/blob/ae64a4be796239a86f40de4b3cc5bd7f43866296/default/hypr/bindings/tiling.lua), [utilities.lua](https://github.com/basecamp/omarchy/blob/ae64a4be796239a86f40de4b3cc5bd7f43866296/default/hypr/bindings/utilities.lua); [ML4W default.lua](https://github.com/mylinuxforwork/dotfiles/blob/1a3b7794738bae6394b226de4adb2426568038a6/dotfiles/.config/hypr/conf/keybindings/default.lua); [JaKooLit Keybinds.conf](https://github.com/JaKooLit/Hyprland-Dots/blob/c093e836764d62346390ba307c9163ca11d0229b/config/hypr/configs/Keybinds.conf); [end-4 keybinds.lua](https://github.com/end-4/dots-hyprland/blob/2f2a376fdb2ad738bf55f693dd0b474b64bb0ab8/dots/.config/hypr/hyprland/keybinds.lua).

Findings:
- **The grammar is universal: modifier + direction focuses, the same + ⇧ moves, modifier + digit picks a workspace, and the same + ⇧ sends to it.** Every config studied follows it. That is the structure to borrow, whatever keys carry it.
- **hjkl is not the WM default.** i3's default is `j k l ;`, sway's is `h j k l`, and all four Hyprland setups use arrows. In the i3/sway sample (the top-starred repos tagged `i3wm`/`sway` + `dotfiles`), two of three i3 configs keep `j k l ;` and one sway config uses Emacs `b n p f`. hjkl for focus is a Vim convention more than a WM one, and Vim mode is where it belongs.
- **Resize is a mode** in i3 and sway: `$mod+r`, then hjkl, leave with Esc or ↵. Omarchy and ML4W use repeated modifier chords instead.
- **WMs stay out of apps' way by claiming one modifier**: Super on Linux. Omarchy's and ML4W's dozens of app bindings all sit on SUPER combinations. On macOS the comparable "free" modifier doesn't exist, which is the next section.

### 3.2 macOS window managers and the system

| | AeroSpace default | yabai + skhd example | Amethyst | Rectangle | macOS |
|---|---|---|---|---|---|
| Modifier | ⌥ (alt) | ⌥, ⇧⌥, ⇧⌘, ⌘⌥ | mod1 = ⌥⇧, mod2 = ⌃⌥⇧ | Spectacle preset ⌘⌥; recommended preset ⌃⌥ | ⌃ and Fn-⌃ |
| Focus | `alt-h j k l` | `alt - h` focus west | `mod1 j k` (cycle) | — | — |
| Move | `alt-shift-h j k l` | `shift+alt - h` swap, `shift+cmd - h` warp | `mod2 j k` swap | — | — |
| Resize | `alt-minus` / `alt-equal` | `shift+alt - a/w` | `mod1 h l` | ⌃⌥− ⌃⌥= | — |
| Workspace N | `alt-1…9` and **`alt-a…z` (every letter)** | `cmd+alt - 1` | throw: `mod2 1…0` | — | ⌃1–9 Desktop N (off by default) |
| Move to workspace | `alt-shift-1…9, a…z` | `shift+cmd - 2` | — | — | — |
| Halves and tiles | `alt-slash`, `alt-comma` layouts | grid | `mod1 space` cycle layout | ⌘⌥ arrows (Spectacle) or ⌃⌥ arrows, ⌃⌥↵ maximize, ⌃⌥E first two thirds | Fn-⌃ arrows, Fn-⌃F fill, Fn-⌃C centre, Fn-⌃R restore |
| Back and forth | `alt-tab` | `cmd+alt - x` | — | — | — |
| Spaces | — | — | — | — | ⌃← ⌃→ move between spaces, ⌃↑ Mission Control, ⌃↓ app windows |

Sources: [AeroSpace default-config.toml](https://github.com/nikitabobko/AeroSpace/blob/78346bcd5f450e5e2e052969b910c27737e3fbb8/docs/config-examples/default-config.toml) (`[mode.main.binding]`); its [goodies.adoc](https://github.com/nikitabobko/AeroSpace/blob/78346bcd5f450e5e2e052969b910c27737e3fbb8/docs/goodies.adoc), which suggests unbinding macOS's `cmd-h`; [yabai examples/skhdrc](https://github.com/koekeishiya/yabai/blob/dd845723416f5fe92af49fad5ebab00369e07edd/examples/skhdrc), whose bindings are commented examples rather than active defaults; [Amethyst README → Keyboard Shortcuts](https://github.com/ianyh/Amethyst/blob/d7b442fc65a1dc87ce71c1ee1ceddb254956665d/README.md#keyboard-shortcuts); [Rectangle WindowAction.swift L707–760](https://github.com/rxhanson/Rectangle/blob/39466aea1a6c942eb3bbdd4a7b5d6da8662106f5/Rectangle/WindowAction.swift#L707-L760) (`spectacleDefault`, `alternateDefault`); [Apple: window tiling shortcuts](https://support.apple.com/guide/mac-help/mchl9674d0b0/mac) (macOS 27); [Apple: work in multiple spaces](https://support.apple.com/guide/mac-help/work-in-multiple-spaces-mh14112/mac); [Apple: Mac keyboard shortcuts](https://support.apple.com/en-us/102650) (published 2026-09-14).

What this means for the app:
- **Any app ⌥+letter binding is dead for AeroSpace users on its defaults.** AeroSpace takes all 26 ⌥-letters and their ⌥⇧ forms. That affects Code's ⌥Z, ⌥L and ⌥⇧F, and Artboard's and Drawing's ⌥-letter keys (inventory #20). ⌥ + arrows are free.
- **⌘⌥ + arrows** is Spectacle-preset Rectangle's halves, plus Chrome's next and previous tab. **⌃⌥ + arrows and letters** belong to Rectangle's recommended preset, including ⌃⌥E (inventory #10). **⌃⌘ + ← →** are Spectacle-preset corners.
- **⌃ + arrows** are Spaces and Mission Control, and **Fn-⌃** is macOS tiling. The app can't use either.
- **What no Mac WM takes by default:** ⌃ + letters (only Cocoa text editing uses them), ⌘-chords with ⌥⌘ or ⌃⌘ + letters, and ⌃⌘ + arrows (apart from Spectacle corners). Rectangle can also "ignore" an app, unregistering its own shortcuts while that app is frontmost ([README L78](https://github.com/rxhanson/Rectangle/blob/39466aea1a6c942eb3bbdd4a7b5d6da8662106f5/README.md)). The keyboard help should tell people about that.

### 3.3 Pane and tab managers

| | tmux default | Zellij "Default" preset | WezTerm (macOS) | kitty (macOS) | Ghostty (macOS) |
|---|---|---|---|---|---|
| Prefix or mode | `C-b` prefix | modes: `Ctrl p` pane, `t` tab, `n` resize, `h` move, `s` scroll, `o` session, `g` lock | none | `kitty_mod` = ⌃⇧, and ⌘ | none |
| Split | `"` below, `%` right | pane mode `d` down, `r` right, `n` new | ⌃⌥⇧ `"` / `%` | ⌘↵ new window | ⌘D right, ⇧⌘D down |
| Focus | arrows; `o` next; `;` last | `Alt h j k l` (always), or pane mode hjkl | ⌃⇧ arrows | `kitty_mod+[ ]` | ⌥⌘ arrows; ⌘[ ⌘] previous and next |
| Resize | `C-arrows`, `M-arrows` | resize mode hjkl and HJKL; `Alt =/−` | ⌃⌥⇧ arrows | `kitty_mod+r`, `⌘R` mode | ⌃⌘ arrows; ⌃⌘= equalize |
| Zoom | `z` | pane `f` | — | — | ⇧⌘↵ |
| Float | `*` new floating, `@` toggle | `Alt f`, pane `w`/`e` | — | — | — |
| Tabs | `c` new, `n p` next/previous, `0–9` | tab mode `h l`/`j k`, `1–9`, `Tab` toggle | ⌘T, ⌘1–9, ⇧⌘[ ], ⌃⇥ | ⌘T, ⇧⌘[ ], ⌃⇥ | ⌘T, ⇧⌘[ ] |
| Close | `x` (confirm) | pane `x` | ⌘W | ⌘W, ⇧⌘D | — |
| Help or palette | `?` list keys, `:` prompt | status bar shows the mode's keys | ⌃⇧P | — | ⇧⌘P |
| Copy mode | `[` | scroll mode `s`, with j k d u, `[ ]` prompts | ⌃⇧X | — | — |

Sources: [tmux key-bindings.c L388–477](https://github.com/tmux/tmux/blob/a73616d781f2af13085691c741cfb0780d365328/key-bindings.c#L388-L477); [Zellij keybinds/default.kdl](https://github.com/zellij-org/zellij/blob/250d1b2a26f9508bdd3542eb42a7da09d4721aed/zellij-utils/assets/keybinds/default.kdl) and [unlock-first.kdl](https://github.com/zellij-org/zellij/blob/250d1b2a26f9508bdd3542eb42a7da09d4721aed/zellij-utils/assets/keybinds/unlock-first.kdl); [WezTerm default-keys.md](https://github.com/wez/wezterm/blob/e68a8ec27727fbbda15e07f0a0737cd5e16481f6/docs/config/default-keys.md); [kitty definition.py](https://github.com/kovidgoyal/kitty/blob/bb1aca6f279f1a5cfa3edd765a71650fe91b6472/kitty/options/definition.py) (`map(…)` defaults); [Ghostty Config.zig L7240–7320](https://github.com/ghostty-org/ghostty/blob/060ff6b52dcfde52112a8376c6cf3e26f4161edf/src/config/Config.zig#L7240-L7320) and [L7125–7140](https://github.com/ghostty-org/ghostty/blob/060ff6b52dcfde52112a8376c6cf3e26f4161edf/src/config/Config.zig#L7125-L7140).

Findings:
- **Zellij is the closest model for "modal without fighting the app inside".** In 2026 it ships two presets:
  - "Default": each mode is one Ctrl key away, and Alt hjkl always focuses.
  - "Unlock first": Zellij starts *locked*, passing everything to the program, and `Ctrl g` unlocks single-key modes. The preset exists explicitly for programs whose Ctrl keys collide.

  This is the same problem as the terminal and the browser page here. Zellij's answer is a lock state plus one escape key. Zellij also shows the current mode's keys in its status bar, which is a which-key equivalent.
- **The macOS terminals converge on the same keys.** Ghostty and iTerm2-style apps use ⌥⌘ + arrows to focus a split, ⌃⌘ + arrows to resize and ⇧⌘[ ] for tabs. WezTerm and kitty use ⌃⇧-based keys from Linux. These are the regular-mode precedents for panes on a Mac.
- **Seamless Vim/pane navigation is a popular rebind.** [vim-tmux-navigator](https://github.com/christoomey/vim-tmux-navigator) (6.3k stars) and [smart-splits.nvim](https://github.com/mrjones2014/smart-splits.nvim) (1.7k) make ⌃hjkl cross Vim splits and tmux panes as one space. This is popularity evidence for ⌃hjkl as the pane-focus key.

### 3.4 Stock Vim and Neovim

From [index.txt L546–608](https://github.com/neovim/neovim/blob/8ffe7eb21c1159abb3384418aeb60c6f5a5d9907/runtime/doc/index.txt#L546-L608):
- **The ⌃W commands:** `h j k l` go to a window; `H J K L` move the window to the far edge; `s` splits and `v` splits vertically; `c` closes and `q` quits; `o` keeps only this one; `w` next, `p` previous; `x` exchanges and `r` rotates; `T` moves to a new tab page; `= + − < > _ |` resize; `n` opens a new window.
- **Tab pages:** `gt` and `gT`, with a count for tab N.
- **History:** ⌃O and ⌃I walk the jumplist; `g;` and `g,` walk the changelist.
- **Links and help:** `gf` goes to the file under the cursor, `gx` opens it with the system, ⌃] follows a tag (with ⌃T back), and `K` looks up the keyword.
- **Sections:** `[[` and `]]`.

Neovim's own default mappings ([vim_diff.txt L143–177](https://github.com/neovim/neovim/blob/8ffe7eb21c1159abb3384418aeb60c6f5a5d9907/runtime/doc/vim_diff.txt#L143-L177)) add:
- `[`/`]` pairs for quickfix (`q`), location list (`l`), tags (`t`), args (`a`) and **buffers (`b`)**; `[d`/`]d` diagnostics; `[<Space>` to add a blank line;
- `gc`/`gcc` comment, and `gO` for the document outline;
- the `gr` LSP prefix: `grn` rename, `gra` code action, `grr` references, `gri` implementation, `grt` type definition; and `K` hover;
- `[[`/`]]` to jump between shell prompts in the terminal (OSC 133).

Vim's default leader is `\`.

### 3.5 Neovim distributions and their Emacs ancestors

| Concept | LazyVim | kickstart | AstroNvim | NvChad | LunarVim | Doom | Spacemacs | Helix |
|---|---|---|---|---|---|---|---|---|
| Leader | Space (localleader `\`) | Space | Space | Space | Space | SPC | SPC (major mode `,`) | Space mode |
| Pane focus | ⌃hjkl | ⌃hjkl | ⌃hjkl | ⌃hjkl | ⌃hjkl (also from terminal) | SPC w | SPC w | ⌃w hjkl |
| Pane resize | ⌃arrows | — | ⌃arrows | — | ⌃arrows, ⌥arrows | SPC w | SPC w | — |
| Split | `<l>-` below, `<l>\|` right | — | `\` below, `\|` right | `<l>h`/`<l>v` terminal | — | SPC w s/v | SPC w | ⌃w s/v |
| Window group | `<l>w` = proxy for ⌃W | — | — | — | — | SPC w = evil-window-map | SPC w windows | Space w = window mode |
| Prev/next buffer | ⇧H / ⇧L, `[b ]b` | — | `[b ]b` | ⇥ / ⇧⇥ | — | — | — | `gp` / `gn` |
| Close buffer | `<l>bd`, `<l>bo` others | — | `<l>c` | `<l>x` | `<l>c` | SPC b k | SPC b d | `:bc` |
| Find files | `<l><space>`, `<l>ff` | `<l>sf` | `<l>ff` | `<l>ff` | `<l>f` | SPC SPC, SPC . | SPC f f | Space f |
| Buffers picker | `<l>,` | `<l><leader>` | `<l>fb` | `<l>fb` | — | SPC , | SPC b b | Space b |
| Grep | `<l>/`, `<l>sg` | `<l>sg` | `<l>fw` | `<l>fw` | — | SPC / | SPC / | Space / |
| Command palette | `<l>:` history, `<l>sC` | `<l>sc` | — | — | — | SPC : | SPC SPC | Space ? |
| Keymaps | `<l>sk`, `<l>?` | `<l>sk` | `<l>fk` | `<l>wK` | — | SPC h | SPC ? | — |
| Explorer | `<l>e` | — | `<l>e` | `<l>e`, ⌃N | `<l>e` | SPC o p | SPC f t | Space e |
| Toggles | `<l>u…` (uz zen, uw wrap, ub background) | `<l>t…` | `<l>u…` | `<l>n`, `<l>rn` | — | SPC t | SPC t, SPC T | — |
| Save | ⌃S | — | `<l>w`, ⌃S | ⌃S | `<l>w` | SPC f s | SPC f s | `:w` |
| Quit | `<l>qq` | — | `<l>q`, `<l>Q` | — | `<l>q` | SPC q | SPC q | `:q` |
| Tab pages or workspaces | `<l><tab>` group | — | `]t [t` | — | — | SPC TAB = workspace | SPC l (layouts) | — |
| AI | `<l>a` (extras) | — | — | — | — | — | SPC a = applications | — |
| Code | `<l>c` | `gr…` | `<l>l` | — | `<l>l` | SPC c | SPC c | Space a, r |
| Move line | ⌥j / ⌥k | — | — | — | ⌥j / ⌥k | — | — | — |

`<l>` is the leader.

Sources:
- LazyVim: [keymaps.lua](https://github.com/LazyVim/LazyVim/blob/301a3f71007c4aa5da5dab82f1a7a08389091224/lua/lazyvim/config/keymaps.lua) (L14 ⌃h, L34 ⇧H, L199 `<leader>-`, L203 `<leader>uz`), [plugins/editor.lua L60–101](https://github.com/LazyVim/LazyVim/blob/301a3f71007c4aa5da5dab82f1a7a08389091224/lua/lazyvim/plugins/editor.lua#L60-L101) (the which-key groups; `<leader>w` proxies `<c-w>`), [snacks_picker.lua](https://github.com/LazyVim/LazyVim/blob/301a3f71007c4aa5da5dab82f1a7a08389091224/lua/lazyvim/plugins/extras/editor/snacks_picker.lua), [options.lua L2–3](https://github.com/LazyVim/LazyVim/blob/301a3f71007c4aa5da5dab82f1a7a08389091224/lua/lazyvim/config/options.lua#L2-L3), [extras/ai/avante.lua](https://github.com/LazyVim/LazyVim/blob/301a3f71007c4aa5da5dab82f1a7a08389091224/lua/lazyvim/plugins/extras/ai/avante.lua) (`+ai`).
- The other distributions: [kickstart init.lua](https://github.com/nvim-lua/kickstart.nvim/blob/8e35dbedb7966e3a95e1f26f9fc1179ab6c68db4/init.lua) (L98, L232–235, L413–416, L555–565); [AstroNvim _astrocore_mappings.lua](https://github.com/AstroNvim/AstroNvim/blob/fc95d5d331b897b1c6b46cbfa4e0251d8d9be6b7/lua/astronvim/plugins/_astrocore_mappings.lua); [NvChad mappings.lua](https://github.com/NvChad/NvChad/blob/87d6a41ec07ab995de912a892749b6b4805ad2b3/lua/nvchad/mappings.lua); [LunarVim keymappings.lua](https://github.com/LunarVim/LunarVim/blob/aa51c20f3404cb482e9c6fd6e5e4a4bf5b1612aa/lua/lvim/keymappings.lua) and [core/which-key.lua](https://github.com/LunarVim/LunarVim/blob/aa51c20f3404cb482e9c6fd6e5e4a4bf5b1612aa/lua/lvim/core/which-key.lua).
- The Emacs ancestors and Helix: [Doom +evil-bindings.el](https://github.com/doomemacs/modules/blob/42a04791696482ad0b174602afd2c0be26ccff50/modules/config/default/+evil-bindings.el) (L336–366: `:` M-x, `.` find file, `,` switch buffer, `SPC` project file, `/` search, `TAB` workspace, `w` window map, `h` help); [Spacemacs keybindings.el L29–102](https://github.com/syl20bnr/spacemacs/blob/a5b59628955046b9c7e9895609851545b3cc70f7/layers/+spacemacs/spacemacs-defaults/keybindings.el#L29-L102) and [dotspacemacs-template.el L242–257](https://github.com/syl20bnr/spacemacs/blob/a5b59628955046b9c7e9895609851545b3cc70f7/core/templates/dotspacemacs-template.el#L242-L257); [Helix keymap.md L169–400](https://github.com/helix-editor/helix/blob/ba40e547426b0f9896c8bdc699a4ab11f2b37dbc/book/src/keymap.md#L169-L400).

Agreement and disagreement:
- **Near-universal (adopt):**
  - Space as leader; ⌃hjkl to focus a pane; a `w` group for windows that mirrors ⌃W (LazyVim, Doom, Spacemacs, Helix);
  - `e` for the explorer (four of five Neovim distributions);
  - `f` for find and `s` for search, with `b` for buffers or tabs;
  - `q` for quit and session, `u` or `t` for toggles, `c` (or `l`) for code;
  - `[x`/`]x` pairs and `g` "goto" prefixes.
- **Contested (choose):**
  - **Fastest finder.** `<l><space>` finds files in LazyVim and Doom but lists buffers in kickstart.
  - **Toggles.** `u` in LazyVim and AstroNvim; `t` in kickstart and Doom.
  - **`<l>w`.** Window group in LazyVim and Doom; Save in AstroNvim and LunarVim.
  - **`<l>q`.** Quit-all in LazyVim; quit the window in AstroNvim and LunarVim.
  - **Buffer cycling.** ⇧H/⇧L (LazyVim) or ⇥ (NvChad).
  - **Resize.** ⌃arrows in three distributions, which macOS reserves for Spaces.

  LazyVim is chosen as tie-breaker: it is one of the two most-starred, it is the most complete, and it agrees with Doom on most groups.

### 3.6 Discoverability: which-key and mini.clue

- **which-key.nvim** shows pending keys after a delay of `200` ms, and `0` for plugin triggers ([config.lua L12–15](https://github.com/folke/which-key.nvim/blob/3aab2147e74890957785941f0c1ad87d0a44c15a/lua/which-key/config.lua#L12-L15)). LazyVim uses its `helix` preset. Groups carry names (`{ "<leader>f", group = "file/find" }`). `expand` lists open buffers or windows inline, and `proxy` borrows another prefix's keys (`<leader>w` → `<c-w>`).
- **mini.clue** needs triggers to be configured and shows its window after `delay = 1000` ([mini-clue.txt L497](https://github.com/echasnovski/mini.nvim/blob/6d5a29e86a7352739506c28e0bc50fe214b5216f/doc/mini-clue.txt#L497)).
- **Zed** shows a pending-keystroke indicator with a countdown. `which_key::ShowPendingBindings` lists what can still match, and a larger which-key menu is a setting ([key-bindings.md L167–215](https://github.com/zed-industries/zed/blob/d36a70661471ec64dce230798121d554930d5c60/docs/src/key-bindings.md#L167-L215)).
- **Helix** opens its Space-mode and goto-mode menus at once.
- **Others:** Zellij keeps the mode's keys in the status bar. Omarchy, ML4W, JaKooLit and end-4 each bind a key-help overlay (§3.1). Superhuman's palette shows each command's key, which teaches as you go ([launcher-rice-research.md §4](launcher-rice-research.md)).

### 3.7 Vim inside other apps

**Zed (gpui, the closest analogue).**
- **Vim mode adds contexts.** `vim_mode == normal | insert | visual | …`, `VimControl`, `vim_operator == …`. A binding's context is an expression evaluated one level at a time ([vim.md → Selecting the correct context](https://github.com/zed-industries/zed/blob/d36a70661471ec64dce230798121d554930d5c60/docs/src/vim.md)).
- **Window commands everywhere but the terminal.** ⌃W (`h j k l`, `H J K L` move, ⇧arrows swap, `x`, `< > + − _ =`, `s v`, `c q`, `o`, `w p`, `gt`) is bound under `VimControl && !menu || !Editor && !Terminal`. It works in vim-normal editors and in every panel, but **not in the terminal**, where ⌃W stays the shell's.
- **Non-editor panes get leader keys.** `:` opens the command palette; `space f`, `space /`, `space w hjkl`, `[b ]b` and `g /` are bound under `!Editor && !Terminal` ([vim.json L930–1010](https://github.com/zed-industries/zed/blob/d36a70661471ec64dce230798121d554930d5c60/assets/keymaps/vim.json#L930-L1010)).
- **The project panel and outline get Vim keys too:** `h l j k`, `gg G`, `−` parent, `%` new file, `d` new folder, `D` delete, `R` rename, `v`/`o` open in a split, `/` search, ⌃U ⌃D (vim.json L1027–1110).
- **Insert mode takes Vim's ⌃ keys over Cocoa's:** ⌃W, ⌃U, ⌃T, ⌃D, ⌃Y, ⌃E, ⌃K (digraph), ⌃V, ⌃R and ⌃O (vim.json L355–385). Pickers never get Vim modes; they get ⌃N, ⌃P, ⌃H, ⌃U and ⌃W (vim.json L1177–1185).
- **Ordinary keys and macOS:**
  - Panes: `cmd-k cmd-arrows` focus, `cmd-k arrows` split, ⌘\ split right, `shift-escape` zoom, ⌘1–9 pane N, ⌃1–9 tab N, ⌘{ ⌘} and ⌥⌘← → tabs, ⌃− back, ⌃⇧− forward, ⌘P files, ⇧⌘P palette.
  - Editing: ⌘\| or ⌃M enclosing bracket, ⌘K in the terminal clears.
  - Sources: [default-macos.json](https://github.com/zed-industries/zed/blob/d36a70661471ec64dce230798121d554930d5c60/assets/keymaps/default-macos.json) L30, L542–545, L573–579, L614–615, L639, L680, L690–691, L724–783, L1384.
  - **Precedence** is "lower context wins, then later binding wins", and a pending multi-key binding waits 1 s ([key-bindings.md L167–180](https://github.com/zed-industries/zed/blob/d36a70661471ec64dce230798121d554930d5c60/docs/src/key-bindings.md#L167-L180)). The app's gpui fork behaves the same.

**VSCodeVim.** The default `vim.leader` is `\`. `vim.handleKeys` hands chosen ⌃ keys back to VS Code, and `vim.useCtrlKeys` is true. Vim applies only `when editorTextFocus` ([package.json](https://github.com/VSCodeVim/Vim/blob/28f027545526363b1c0c577b71a3e175c3285123/package.json)). Outside the editor, people add [VSpaceCode](https://github.com/VSpaceCode/VSpaceCode) (1.5k stars), a Spacemacs-style Space menu for VS Code's panels. This is evidence of demand for exactly the "Vim outside text" layer recommended here.

**VS Code (macOS defaults)** ([doc.keybindings.osx.json](https://github.com/microsoft/vscode-docs/blob/5853196257872897faaabfb530ed83923878eb81/build/keybindings/doc.keybindings.osx.json)):

| Area | Keys |
|---|---|
| Splits and groups | ⌘\ split, `⌘K ⌘\` split down, `⌘K ⌘←→↑↓` focus group, ⌘1–⌘9 group N, `⌘K ⌘M` maximize group, ⌃⌘→ move editor to next group |
| Editors (tabs) | ⌃1–⌃9 editor N, ⇧⌘[ ] and ⌥⌘← → previous and next editor, ⇧⌘T reopen closed, ⌘W close, `⌘K ↵` keep open, ⌃⇥ editor picker |
| Navigation | ⌃− and ⌃⇧− back and forward, ⌘P quick open, ⇧⌘P or F1 commands, ⇧⌘O symbol |
| Workbench | ⌘B sidebar, ⌘J panel, ⌃` terminal, ⇧⌘E explorer, ⇧⌘F search, `⌘K Z` zen, ⌃⌘F full screen |

**Obsidian.**
- **Formatting and editing:** ⌘B bold, ⌘I italic, ⇧⌘K delete line, Esc simplify selection, and Cocoa's motion keys ([Editing shortcuts.md](https://github.com/obsidianmd/obsidian-help/blob/3b2c579d4bb7ceb878809ca4e6e89a94e18ae69b/en/Editing%20and%20formatting/Editing%20shortcuts.md)).
- **Tabs:** ⌘T new tab; ⌃⇥ and ⌃⇧⇥ cycle; ⌘1–8 tab N, ⌘9 last; ⇧⌘T reopen closed ([Tabs.md](https://github.com/obsidianmd/obsidian-help/blob/3b2c579d4bb7ceb878809ca4e6e89a94e18ae69b/en/User%20interface/Tabs.md)).
- **Palettes and search:** ⌘P is the command palette ([Command palette.md](https://github.com/obsidianmd/obsidian-help/blob/3b2c579d4bb7ceb878809ca4e6e89a94e18ae69b/en/Plugins/Command%20palette.md)) and ⌘O the quick switcher ([Quick switcher.md](https://github.com/obsidianmd/obsidian-help/blob/3b2c579d4bb7ceb878809ca4e6e89a94e18ae69b/en/Plugins/Quick%20switcher.md)). ⇧⌘F is search ([Search.md](https://github.com/obsidianmd/obsidian-help/blob/3b2c579d4bb7ceb878809ca4e6e89a94e18ae69b/en/Plugins/Search.md)).
- **Vim:** "Vim key bindings" is a single toggle for the editor ([Settings.md L177–179](https://github.com/obsidianmd/obsidian-help/blob/3b2c579d4bb7ceb878809ca4e6e89a94e18ae69b/en/User%20interface/Settings.md#L177-L179)), CodeMirror's Vim in the note body only.
- **obsidian-vimrc-support** (1.5k stars) shows what users add first: `nmap <C-o> :back` and `<C-i>` forward (the jumplist mapped to Obsidian's history), and `<C-w>h`-style window commands through `obcommand` ([README L47–55](https://github.com/esm7/obsidian-vimrc-support/blob/1ff5d97afcf3161f202aa460697233d550f6aa3f/README.md#L47-L55)).

**Logseq** ([shortcut/config.cljs](https://github.com/logseq/logseq/blob/25b5ecf9cceb0f0939925f63d0a834b159bc8766/src/main/frontend/modules/shortcut/config.cljs)):
- **Palettes and history:** ⌘K search, ⇧⌘P command palette, ⌘[ ⌘] back and forward.
- **Editing:** ⌘L insert link; ⌘B and ⌘I; ⇧⌘H highlight; ⇧⌘S strikethrough; ⌘↵ cycle todo; ⌘↑ and ⌘↓ collapse and expand; ⇧⌘↑ and ⇧⌘↓ move block; ⌘. zoom in and ⌘, zoom out; ⌥↑ ⌥↓ select block.
- **Single-letter sequences while not editing.** `g` goes to places: `g j` journals, `g h` home, `g a` all pages, `g g` graph, `g n`/`g p` next and previous journal, `g s` shortcuts. `t` toggles: `t r` and `t l` sidebars, `t t` theme, `t w` wide, `t d` document mode, `t o` open blocks. `?` shows help.

  Logseq is the clearest proof that a notes app can offer Vim-flavoured keys outside editing without a Vim mode.

**Helix.** A `Space` menu, a `g` goto mode (`g d` definition, `g r` references, `g n`/`g p` next and previous buffer, `g a` last file), ⌃w window mode (`s v h j k l q o`, `H J K L` swap), and `[`/`]` pairs (`d` diagnostic, `f` function, `t` type, `p` paragraph, `g` change, `Space` new line). See [keymap.md](https://github.com/helix-editor/helix/blob/ba40e547426b0f9896c8bdc699a4ab11f2b37dbc/book/src/keymap.md#L169-L400).

**Web navigation.**

| Action | Vimium | Tridactyl | qutebrowser |
|---|---|---|---|
| Scroll | j k h l, d u half page, gg G | j k | j k |
| Back, forward | H L | H L | H L |
| Next, previous tab | **K / J** (and gt gT) | **K / J** (and gt gT) | **J / K** (gt is a tab picker) |
| Close tab, undo close | x, X | d, u | d, u |
| Open, new tab | o, O; t new tab | o, O; t tabopen | o, O |
| Hints, new tab, copy link | f, F, yf | f, F | f, F, ;y |
| Copy URL | yy | yy (ym Markdown, yt title) | yy (yt title) |
| Find | / n N | / | / n N |
| Focus input | gi | gi | gi |
| Next or previous page link, up | ]] [[, gu gU | ]] [[ | — |
| Reload | r, R hard | r, R | r, R |
| Zoom | zi zo z0 | zi zo zz | — |
| Insert or passthrough | i (Esc leaves) | ⇧Insert ignore mode; ⌃, escape hatch | ⌃V passthrough (⇧Esc leaves); ⇧Esc in insert sends Esc to the page |
| Auto insert on focus | yes | yes | `input.insert_mode.auto_enter: true`, `auto_leave: true` |

Sources: [Vimium commands.js L406–494](https://github.com/philc/vimium/blob/5aa29614bf1dce05e0d316f8c38722e17f9b38c3/background_scripts/commands.js#L406-L494); [Tridactyl config.ts L296–430](https://github.com/tridactyl/tridactyl/blob/a296f0728d10f9a67a38555f38b85a1d4b726021/src/lib/config.ts#L296-L430) and L198–223 (ignore and insert maps); [qutebrowser configdata.yml](https://github.com/qutebrowser/qutebrowser/blob/9f6e299812611d2d5f5b52e698b443898d90815f/qutebrowser/config/configdata.yml) (L1905–1925 insert mode, L3676–3895 `bindings.default`).

**Vim-key readers.** zathura uses J/K for next and previous page; hjkl scroll; ⌃D ⌃U half page; ⌃F ⌃B and Space full page; gg G and *n*G; ⌃O ⌃I jumplist; `/ ? n N`; `f` follow link; `s` fit width and `a` best fit; Tab for the index; `d` dual page; ⌃R recolor; `+ − =` and `zI zO z0` zoom; `m`/`'` quickmarks. Its H and L go to the top and bottom of the page ([zathura.1.rst L79–160](https://github.com/pwmt/zathura/blob/6889036e71c76fa49b0cebc074ecf85991e995d1/doc/man/zathura.1.rst#L79-L160)).

### 3.8 Regular mode: macOS, browsers, editors

**Apple HIG → Keyboards** ([page](https://developer.apple.com/design/human-interface-guidelines/keyboards); read through its JSON data endpoint, page metadata 2025-06-09):
- "Respect standard keyboard shortcuts … don't repurpose standard keyboard shortcuts for custom actions", unless the action makes no sense in the app.
- "Prefer the Command key as the main modifier … Shift as a secondary modifier … Use the Option modifier sparingly … **Avoid using the Control key as a modifier**", because the system uses it.
- If a modifier other than ⌘ is needed, use it only with letters.
- Don't add a modifier to an existing shortcut to make an unrelated command; for example, ⇧⌘Z must relate to ⌘Z.
- The standard table defines, among others:

| Keys | Action |
|---|---|
| ⌘, | Settings |
| ⌘. | Cancel an operation |
| ⌘? | Help |
| ⌘E | Use selection for find |
| ⌘F ⌘G ⇧⌘G | Find, next, previous |
| ⌘H, ⌥⌘H | Hide, hide others |
| ⌘M | Minimize |
| ⌘B ⌘I ⌘U | Bold, italic, underline |
| ⌘[ ⌘] | Align |
| ⌃⌘F | Full screen |
| ⌘` | Next window |
| ⌃F2–⌃F7, ⌃⇥ | Keyboard focus |

**Cocoa text editing.** AppKit's `StandardKeyBinding.dict` "include[s] a large number of Emacs-compatible control key bindings", customizable through `~/Library/KeyBindings/DefaultKeyBinding.dict` ([Text System Defaults and Key Bindings](https://developer.apple.com/library/archive/documentation/Cocoa/Conceptual/EventOverview/TextDefaultsBindings/TextDefaultsBindings.html)). Apple's support page lists them: ⌃A ⌃E line start and end, ⌃F ⌃B ⌃P ⌃N, ⌃L centre, ⌃O open a line, ⌃T transpose, ⌃K kill to end of paragraph, ⌃Y yank, ⌃H ⌃D delete ([Mac keyboard shortcuts](https://support.apple.com/en-us/102650)). The note and code editors already implement most of them.

**macOS system-reserved keys the app must not take:**

| Keys | System use |
|---|---|
| ⌘Space, ⌥⌘Space | Spotlight |
| ⌃Space, ⌃⌥Space | Input sources |
| ⌃⌘Space | Character Viewer |
| ⌘⇥, ⇧⌘⇥ | App switcher |
| ⌘`, ⇧⌘` | Window cycling |
| ⌘H, ⌥⌘H | Hide, hide others |
| ⌘M, ⌥⌘M | Minimize |
| ⌘Q | Quit |
| ⌥⌘Esc | Force Quit |
| ⌃↑, ⌃↓ | Mission Control, app windows |
| ⌃←, ⌃→ | Spaces |
| ⌃1–⌃9 | Desktop N, when enabled |
| Fn-⌃ arrows, Fn-⌃F, Fn-⌃C, Fn-⌃R | Window tiling |
| ⌃⌘F | Full screen |
| ⇧⌘3, ⇧⌘4, ⇧⌘5 | Screenshots |
| ⇧⌘6 | Siri on a selected area (macOS 27) |
| ⌃F1–⌃F8 | Keyboard focus |
| ⌘? | Help |
| ⌘, | Settings |

**Browsers.**
- **Safari:** ⌃⇥ and ⇧⌘] next tab; ⌃⇧⇥ and ⇧⌘[ previous; ⌘1–8 and ⌘9; ⇧⌘T reopen; ⌘W; ⌘[ ⌘] back and forward; ⌘L address field; ⌘F; ⌃⌘1 bookmarks sidebar; ⇧⌘\ tab overview; ⇧⌘R Reader; ⌘+ ⌘− ([Safari shortcuts](https://support.apple.com/guide/safari/keyboard-and-other-shortcuts-cpsh003/mac)).
- **Chrome (Mac):** ⌘T; ⇧⌘T; ⌥⌘→ and ⌥⌘← next and previous tab; ⌘1–8 and ⌘9; ⌘W; ⌘[ and ⌘← back; ⌘] and ⌘→ forward; ⌘L; ⇧⌘R hard reload; ⌘F ⌘G ⇧⌘G; ⌘+ ⌘− ⌘0; ⌘Y history; ⌥⌘B bookmarks manager; ⌘D bookmark; ⇧⌘J downloads; ⌥⌘I developer tools ([Chrome shortcuts](https://support.google.com/chrome/answer/157179)).
- **Arc:** its shortcut article is gone. The help centre's search shows an excerpt of its 2021 release notes: "Sometimes shortcuts between the webpage and the browser conflict. In this update, we will always prioritize shortcuts for your". The excerpt ends there, so the rest is not quoted. That is weak evidence that Arc gave conflicts to the browser, which is the policy recommended here too: ⌘ keys stay the app's, and unmodified keys go to the page.

**Zed and VS Code** are summarised in §3.7.

---

## 4. Principles

### 4.1 Near-universal conventions to adopt

- **⌘ for app commands; ⌃ only for text editing, and in Vim mode for Vim's own ⌃ keys (HIG).** ⇧ adds a related variant. ⌥ is for power features, and never ⌥+letter for anything people need, because AeroSpace takes those and they type characters.
- **The HIG standards:** ⌘, ⌘Q ⌘W ⌘T ⌘N ⌘S ⌘F ⌘G ⇧⌘G ⌘Z ⇧⌘Z ⌘X ⌘C ⌘V ⌘A ⌘B ⌘I ⌘+ ⌘− ⌘0 ⌘. ⌘?. Plus the browser, Obsidian and Zed standards: ⌘1–9 tab N, ⌃⇥ next tab, ⇧⌘T reopen, ⌘[ ⌘] back and forward, ⌘L address bar.
- **WM grammar:** direction focuses, ⇧+direction moves, digit picks a workspace, ⇧+digit sends to it.
- **The Vim core:** ⌃W window commands, ⌃hjkl focus, gt/gT, ⌃O/⌃I history, `[x`/`]x` pairs, `g` goto prefixes, `/ n N` search, `:` commands, Space leader with named groups, which-key popups.
- **Browser Vim:** `f` hints, `H`/`L` history, `yy` copy URL, `gi` focus input, `/` find, `i` to hand keys to the page.

### 4.2 Contested, with a choice

| Question | Options | Choice | Why |
|---|---|---|---|
| Leader | Space · `,` · `\` | **Space**, with `\` as alternative | Space: all five distributions, Doom, Spacemacs, Helix and Zed. `\` is Vim's default, VSCodeVim's and LazyVim's localleader. `\` covers panes where Space is pan, play or focus. `,` is Vim's reverse-`;` motion and Spacemacs' major-mode leader, which already lives under `<leader>m`. |
| Applet-local commands | `,` · `\` · `<leader>m` | **`<leader>m`** ("mode"), the same letter in every applet | Spacemacs `SPC m` / `,`; Doom localleader. One discoverable place per applet. |
| ⇧H / ⇧L in non-text panes | history (Vimium, Tridactyl, qutebrowser) · tabs (LazyVim) | **History** | The three browser extensions agree. Tabs already have gt/gT, `[b ]b` and ⌃⇥. In note normal mode, H and L keep Vim's screen motions. |
| J/K in the browser | Vimium and Tridactyl: K next · qutebrowser: J next | **Not bound to tabs.** In PDF and EPUB, J/K are next and previous page (zathura) | The extensions disagree on direction. |
| Close tab in non-text panes | `x` (Vimium) · `d` (Tridactyl, qutebrowser) | **`x`**, and `X` reopens | Vimium is the most used (27k stars). `d`/`u` stay half-page scroll, as in Vim and Vimium. |
| Insert-mode ⌃ keys | Vim's (Zed) · Cocoa's | **Hybrid:** Vim's ⌃W ⌃U ⌃H ⌃O ⌃R ⌃T ⌃D ⌃V; Cocoa's ⌃A ⌃E ⌃F ⌃B ⌃N ⌃P ⌃K | Mac users rely on ⌃A, ⌃E and ⌃K everywhere. Vim's insert ⌃E and ⌃Y are rarely used. |
| Pane focus in regular mode | ⌥⌘ arrows (Ghostty, iTerm2) · ⌃⌘ arrows · `⌘K` chords (VS Code, Zed) · F6 only | **⌥⌘ arrows**, with F6 kept | ⌘K is the palette, so chords would delay it by 1 s. ⌥⌘↑↓ stay Add cursor in Code (VS Code); there the deeper context wins and F6 or ⌃W reach other panes. |
| Command palette | ⌘P (Obsidian) · ⇧⌘P (VS Code, Zed, Logseq, Ghostty, WezTerm) | **Both**, scoped to Commands | One palette with scopes already exists (⌘K, ⇧⌘K). The HIG's ⌘P (Print) doesn't apply to a notes OS. See Q3. |
| Resize in Vim mode | ⌃arrows (LazyVim, AstroNvim, LunarVim) · ⌃W `< > + −` · resize mode | **⌃W `< > + − =`, and `<leader>wr` sticky resize mode with hjkl** (i3/sway mode, Zellij resize mode) | macOS takes ⌃ arrows. |

### 4.3 App-specific (ours to design)

- **Layers and precedence.** From top to bottom:
  1. macOS reserved keys (never bound);
  2. modal overlays: dialogs, palettes, menus, which-key, layout mode, which take all input (as the overlay rule already requires);
  3. the applet's own context;
  4. the pane workspace;
  5. global.

  Vim mode inserts a modal layer between 3 and 4. It applies only when the focused element is not taking typed text: text in insert mode, terminal, page field, picker. The ⌘ layer (4 and 5) is the same in both modes.
- **What normal mode is in each applet.** Text panes (notes, chat composer, code) get full Vim. Non-text panes get "navigation normal": scroll with hjkl, `/` search, hints, history, the leader and ⌃W. Canvases keep their own single-letter tool keys (tldraw and PureRef conventions are already modal by design) and add only `\` leader, ⌃W, ⌃hjkl and `:`.
- **Insert is decided by focus, as in qutebrowser.** Focusing a text field, page input, picker or terminal enters insert. Esc leaves to normal, blurring a page field. In the chat composer and notes, Esc stays in the editor in normal mode; a second Esc in normal mode returns focus to the pane (Zed's `escape` → ToggleProjectPanelFocus pattern).
- **Escape is app-first only when the app owns pending state:** a key sequence, hints, find, insert mode, a menu or a drag. Otherwise it goes to the page or shell, which keeps Zen mode's rule that a page's fullscreen video leaves with Esc. ⇧Esc sends Esc to the page or program (qutebrowser).
- **Passthrough** (`i` in browser normal, Vimium) gives every key to the page until Esc. A per-site list starts pages in passthrough (Vimium excluded URLs, Tridactyl `blacklistadd`), for sites with their own keyboard UIs: docs editors, Figma, games.
- **The terminal never gets normal mode on Esc** (shells and TUIs need Esc). ⌃\ ⌃N enters terminal-normal (Neovim). It has scrollback motions, `/`, `v` and `y`, and `[[`/`]]` for prompts (Neovim's OSC 133 default, Zellij's scroll mode). `i` or `a` return to the shell.
- **Discoverability.**
  - A which-key popup opens 200 ms after a prefix (which-key's default), and at once after the leader (Helix). It uses the floating material, never a glow.
  - The palette shows each command's keys in the current mode (Superhuman).
  - `?` in normal mode or ⌘? shows the context's keys.
  - The cursor shape and the pane's mode badge show the mode.
- **Workspaces are the app's "WM workspaces"**: ⌃digit to show one, ⌃⇧digit to send a tab to one (the i3 grammar), `<leader><tab>` in Vim mode (Doom's `SPC TAB` workspace group).

---

## 5. Draft keymaps

**How to read the tables.**
- **Proposed** marks an action or key that doesn't exist today. Unmarked rows are current.
- **Vim** lists keys in the Vim mode's normal state unless noted, and in every mode the ⌘ layer of the Regular column also applies. `<l>` is the leader (Space or `\`); `<m>` is `<l>m`, the applet's local menu.
- Every ⌘ key in the Regular column also works in Vim mode, so the Vim column lists only what Vim mode adds.

Precedent abbreviations:

| Short | Source | Short | Source |
|---|---|---|---|
| HIG | Apple HIG | Saf, Chr | Safari, Chrome |
| VSC | VS Code | Zed | Zed |
| Obs | Obsidian | Lsq | Logseq |
| Gh | Ghostty | WT | WezTerm |
| kit | kitty | tmux | tmux |
| Zj | Zellij | Nv | stock Vim and Neovim |
| LV | LazyVim | KS | kickstart |
| AN | AstroNvim | NC | NvChad |
| LuV | LunarVim | Doom | Doom Emacs |
| SM | Spacemacs | Hx | Helix |
| Vmm | Vimium | Tri | Tridactyl |
| qb | qutebrowser | zat | zathura |
| WM | i3, sway, Hyprland and Omarchy together | Aero | AeroSpace |

### 5.1 Global and app

| Action | Regular | Vim | Precedent | Notes |
|---|---|---|---|---|
| Settings | ⌘, | ⌘, (no leader form) | HIG | Keep. |
| Quit | ⌘Q | `<l>qq` | HIG; LV `qq` | `<l>q` group: `qq` quit; proposed `qr` restart, `qs` save the workspace layout. |
| Search everything (palette) | ⌘K | ⌘K (`<l><space>` is Quick open, `<l>/` text search) | Lsq ⌘K; launcher research | Keep as the universal search. |
| Open tabs | ⇧⌘K | `<l>,` | LV `<l>,` buffers; Doom `SPC ,` | Confirmed product decision (Sept 25). Must win in Code too (inventory #2). |
| **Commands** palette (proposed scope) | ⇧⌘P and ⌘P | `:` (non-text panes), `<l>:` | VSC/Zed/Lsq/Gh ⇧⌘P; Obs ⌘P; Zed `:` | The same palette, Commands scope, listing each command's keys. Q3. |
| **Quick open notes and files** (proposed scope) | ⌘O | `<l><space>`, `<l>ff` | Obs ⌘O quick switcher; LV `<l><space>` and `<l>ff` | The palette in Notes and Files scope. Open vault keeps its File-menu item. |
| Keyboard help | ⌘? (⇧⌘/) | `?` (non-text), `<l>?`, `<l>sk` | HIG ⌘?; SM `?`; LV `<l>?`, `<l>sk` | Proposed. The current context's keys from the registry. |
| Zen mode | ⌃⌘Z | `<l>uz` | LV `uz` zen | Keep ⌃⌘Z. ⌃⌘F stays macOS full screen. |
| Add selection or page to chat | ⌘L (⇧⌘L in the browser) | `<l>aa` | Cursor's keymap in Zed: ⌘L `AddSelectionToThread` | Browser ⌘L becomes the address bar; Q5. |
| History (web) | ⇧⌘H | `<l>sh` | Firefox ⇧⌘H; KS/LV `s` group | Keep. |
| Web bookmarks | ⇧⌘O | `<l>sb` | Firefox ⇧⌘O | Keep. |
| Toggle Vim mode (proposed) | palette and Settings only | same | VSC/Zed: command only | No key, so it can't be hit by accident. |
| Hide, minimize, full screen | ⌘H ⌘M ⌃⌘F | same | HIG, macOS | System; never rebound. |
| Cancel or stop the current operation (proposed) | ⌘. | ⌃C in normal | HIG ⌘. | Stops a page load, an agent reply or a running cell, depending on focus. |

### 5.2 Window, pane, tab and workspace

| Action | Regular | Vim | Precedent | Notes |
|---|---|---|---|---|
| New tab (applets launcher) | ⌘T | `<l>bn`, `<l>oa` | Saf/Chr/Obs ⌘T; Doom `o` open | Keep. |
| Close tab | ⌘W | ⌃W c, ⌃W q, `<l>bd`; `x` in non-text panes | HIG; Nv ⌃W c; Zed; LV `bd`; Vmm `x` | |
| Reopen closed tab | ⇧⌘T (proposed; now ⌥⌘T) | `X` (non-text), `<l>bu` | Saf/Chr/VSC/Obs/Zed ⇧⌘T; Vmm `X` | Q4: Insert template moves. |
| Recently closed list | (menu) → palette scope | `<l>bU` | — | Proposed palette scope "Recently closed". |
| Keep preview tab open | ⇧⌘↵ | `<l>bp` | VSC `⌘K ↵`; LV `bp` pin | Keep. |
| Show tab 1–8, last | ⌘1–⌘8, ⌘9 | `1gt`…`9gt`, `g$` | Saf/Chr/Obs; Nv `Ngt`; Vmm `g$` | Keep. |
| Next, previous tab | ⌃⇥ ⌃⇧⇥, **⇧⌘] ⇧⌘[** (proposed) | gt gT, `]b` `[b` | Saf/Obs ⌃⇥; Saf/VSC/kit/WT/Gh ⇧⌘[ ]; Nv; Zed | ⇧⌘[ ] in chat now switch chats; Q7. |
| Alternate (last) tab (proposed) | palette | `<l>bb`, `<l>`\`` | LV `bb` and `` ` ``; Doom `` ` `` | — |
| Move tab left, right (proposed) | ⌃⇧⌘[ ⌃⇧⌘] | `<l>b<` `<l>b>` | Vmm `<< >>`; WT ⌃⇧PgUp/PgDn | Today only in Tab ▸ Move. |
| Close other tabs, close tabs to the right | menu → palette | `<l>bo`, `<l>br` | LV `bo` | |
| Minimize tab, pane | menu → palette | `<l>bm`, `<l>wM` | — | ⌘M is the system's (current decision). Minimized tabs list: `<l>sm`. |
| Float or dock tab | ⌃⌘V | `<l>bf` | Hypr Super+V float | Keep. |
| Split right | ⌘\ | ⌃W v, `<l>\|`, `<l>wv` | VSC/Zed ⌘\; Nv/Zed/Hx ⌃W v; LV `<l>\|` | |
| Split down | ⇧⌘\ (⌘\|) | ⌃W s, `<l>-`, `<l>ws` | Nv/Zed/Hx ⌃W s; LV `<l>-` | Must win in Code: move Jump to bracket to ⌃M (Zed). |
| Move tab to a new split right or below (proposed) | ⌥⌘\ / ⌥⇧⌘\ | `<l>wV`, `<l>wS` | Zellij `]`/`[` break pane; Nv ⌃W T | Today Tab ▸ Move ▸ To a new split. |
| Focus pane left, right, up, down (proposed) | ⌥⌘ ← → ↑ ↓ | ⌃h ⌃l ⌃k ⌃j; ⌃W h l k j | Gh/iTerm2 ⌥⌘ arrows; LV/KS/AN/NC/LuV ⌃hjkl; Nv/Zed/Hx | ⌃hjkl in every normal context, never in insert or the terminal. |
| Focus next, previous pane | F6 ⇧F6 | ⌃W w, ⌃W p | HIG ⌃F6; Nv | Keep F6. |
| Swap with neighbour (proposed) | ⌥⇧⌘ ← → ↑ ↓ | ⌃W ⇧arrows; ⌃W x (with the next) | WM ⇧+direction; Om SUPER+SHIFT arrows swap; Zed ⌃W ⇧arrows; Nv ⌃W x | Today Pane ▸ Swap. |
| Move pane to a side (proposed) | (menu) | ⌃W H J K L | Nv ⌃W HJKL; Zed `MovePane*`; i3/sway ⇧hjkl | Today Pane ▸ Move. |
| Resize: wider, narrower, taller, shorter (proposed) | ⌃⌘ → ← ↓ ↑ | ⌃W > < + −; `<l>wr` sticky resize mode (hjkl, Esc or ↵ leaves) | Gh ⌃⌘ arrows; Nv; i3/sway resize mode; Zj | Today Pane ▸ Resize. |
| Equalize (proposed) | ⌃⌘= | ⌃W = | Gh ⌃⌘=; Nv; Zed | New action. |
| Maximize or restore pane | ⇧⌘M | ⌃W _, ⌃W z, `<l>wm` | tmux `z`; Zed ⌃W _; LV `wm` zoom | Keep. |
| Float or dock pane (proposed key) | ⌥⌘V | `<l>wf` | Hypr `V`; Zj `Alt f`, pane `e` | |
| Close pane: all its tabs (proposed) | ⇧⌘W | `<l>wd` | Saf ⇧⌘W (close window); LV `wd` | Contested; see Q9. |
| Close every other pane (proposed) | palette | ⌃W o | Nv `:only`; Zed; Hx | |
| Toggle split direction (proposed) | (palette) | `<l>wt` | Hypr/Om SUPER+J togglesplit; i3 `$mod+e` | New action. |
| Edit layout (layout mode) | ⌃⌘L (proposed) | `<l>we` | i3 resize mode | In Vim mode, layout mode also takes hjkl alongside arrows. |
| Reset pane arrangement | palette | `<l>wR` | — | |
| Pane settings | menu | `<l>w,` | — | |
| Workspace 1–8, last | ⌃1–⌃8, ⌃9 | `<l><tab>1…9` | WM `$mod+N`; Aero `alt-N`; Doom `SPC TAB N` | Keep; see Q8 for macOS Desktop N. |
| Send tab to workspace N (proposed) | ⌃⇧1–⌃⇧9 | `<l><tab>m` then N | WM `$mod+Shift+N`; Aero `alt-shift-N` | Today Tab ▸ Move ▸ To workspace. |
| Next, previous workspace | ⌃⌥E ⌃⌥Q | `<l><tab>]` `<l><tab>[` | Zen browser; LV `<tab>]` `[` | Rectangle's recommended preset takes ⌃⌥E (Q8). |
| Last workspace (proposed) | — | `<l><tab><tab>` | Aero `alt-tab` back-and-forth; Doom `SPC TAB` `` ` `` | |
| New, rename, delete workspace | list → palette | `<l><tab>n`, `<l><tab>r`, `<l><tab>d` | LV `<tab>d`; Doom | |

### 5.3 Navigation: history, links, search, notes

| Action | Regular | Vim | Precedent | Notes |
|---|---|---|---|---|
| Back, forward (every pane with history) | ⌘[ ⌘]; also ⌃− ⌃⇧− | ⌃O ⌃I; `H` `L` in non-text panes | Saf/Chr/Lsq ⌘[ ]; VSC/Zed ⌃−; Nv jumplist; obsidian-vimrc ⌃O; Vmm/Tri/qb H L | Extend the interceptor to browser, EPUB, Learn and chat. Code keeps ⌘[ ⌘] for indent (VSC) and uses ⌃−. |
| Follow link at cursor | click | `gf`, ⌃] | Nv `gf`, ⌃] | |
| Follow link in a split (proposed) | ⇧-click (current) | `gF`, ⌃W f | Hx window `f`; Nv ⌃W f | |
| Open link in a background tab | ⌘-click | `<m>o` | Chr | |
| Open link externally (proposed) | ⌥⌘-click | `gx` | Nv `gx` | |
| Find in pane | ⌘F, ⌘G ⇧⌘G, F3 ⇧F3 | `/` `?` `n` `N` | HIG; Nv | |
| Search the vault (Search applet; proposed key) | ⇧⌘F | `<l>/`, `<l>sg` | Obs/VSC/Zed ⇧⌘F; LV `<l>/` | |
| Outline (proposed key) | palette | `gO`, `<l>ss` | Nv `gO`; LV `ss` symbols | ⇧⌘O stays web bookmarks. |
| References and backlinks (proposed key) | palette | `gr` | Nv `grr`; Hx `gr` | |
| New note | ⌘N | `<l>nn` | HIG ⌘N; Doom `SPC n` notes | `<l>n` notes group (Doom). |
| New note with options | ⇧⌘N | `<l>nN` | — | |
| Daily note | ⇧⌘D | `<l>nd` | — | |
| Insert template | ⌥⇧⌘T (proposed; now ⇧⌘T) | `<m>T`, `/template` | — | Q4. |
| Files: toggle and reveal (proposed keys) | ⇧⌘E | `<l>e`, `<l>fe` reveal | VSC/Zed ⇧⌘E; LV/AN/NC/LuV `<l>e` | ⇧⌘E stays chat effort inside a chat. |
| Recent files, bookmarks, calendar and other views | palette | `<l>fr`, `<l>sb`, `<l>oc`, … | LV `fr` | The `<l>o` "open" group (Doom) lists every applet. |

### 5.4 Notes: text, blocks, outline

**Regular mode** keeps all 81 current `NotolibraEditor` bindings (Cocoa motion and Emacs keys, ⌘D, ⇧⌘L, ⌘↵, ⇧⌘B, ⌘E, ⌘U and the rest; inventory §1), with these changes:

| Action | Regular | Vim | Precedent | Notes |
|---|---|---|---|---|
| Bold, italic (proposed) | ⌘B, ⌘I | `<m>b`, `<m>i` (visual: wraps) | HIG; Obs; Lsq | Missing today. |
| Strikethrough, highlight, inline code (proposed) | ⇧⌘X strikethrough; highlight and inline code via the palette | `<m>s`, `<m>h`, `<m>c` | Lsq ⇧⌘S/⇧⌘H (both taken here); Google Docs ⇧⌘X | Only ⇧⌘X has a clean key. Highlight and code go to the palette and `<m>`. |
| Insert link (proposed) | ⌥⌘K, and pasting a URL over a selection | `<m>l` | Obs ⌘K and Lsq ⌘L (both taken) | Q3. |
| Toggle task checkbox (proposed) | ⌥⌘↵ | `<m>x` | Lsq ⌘↵ (here Insert blank line, VSC) | |
| Indent, outdent | ⇥ ⇧⇥ | `>>` `<<`, visual `>` `<` | Nv | ⌘] ⌘[ are history in notes (confirmed Sept 21). |
| Move line or block up, down (proposed) | ⌥↑ ⌥↓ | `[e` `]e`, ⌥k ⌥j | VSC/Code applet ⌥↑↓; Zed `[e ]e`; LV/LuV ⌥jk; Lsq ⇧⌘↑↓ | |
| Fold or unfold heading or list item (proposed keys) | ⌥⌘[ ⌥⌘] | `zc` `zo` `za` | VSC/Code applet ⌥⌘[ ]; Nv `z` | Matches the context menu's fold commands. |
| Fold all, unfold all | ⌥⇧⌘[ ⌥⇧⌘] | `zM` `zR` | VSC; Nv | |
| Collapse to level N (proposed) | palette | `zm` `zr` (one level at a time), `<m>1`…`<m>6` (to level N) | Nv foldlevel | The "Collapse till this level" feature. |
| Next, previous heading (proposed) | — | `]]` `[[` | Nv sections | |
| Next, previous link (proposed) | — | `]o` `[o` | ours | `]l` is Neovim's location list; `o` for "out-link". |
| Next, previous suggestion or change (proposed) | — | `]c` `[c` | Nv diff `]c`; KS hunks | For note suggestions and review. |
| Next, previous misspelling | — | `]s` `[s` | Nv spell | When spellcheck lands. |
| Choose block reference, embed | ⇧⌘B, ⌥⇧⌘B | `<m>r`, `<m>R` | ours | Keep. |
| Copy block embed | ⌘E | `<m>e` | ours | Keep (HIG's ⌘E is Use selection for find). |
| Cycle view: live, reading, source (proposed) | palette | `<m>v` | Obs ⌘E (taken) | |
| Comment `%%` (proposed) | ⌘/ | `gc`, `gcc` | Nv `gc`; VSC ⌘/ | |
| Save | ⌘S | `:w`, ⌃S | HIG; LV ⌃S | Autosave stays on. |

**Vim-mode text model (notes, chat composer, code).**
- Normal, insert, visual (charwise, linewise, ⌃V block), replace and operator-pending modes. Counts, registers (the unnamed register synced to the system clipboard by default, unlike VSCodeVim's `useSystemClipboard: false`, because this is a Mac app), dot repeat, marks, text objects (`iw`, `ip`, `i"`, `i(`) plus Markdown ones (proposed `il`/`al` link, `ib`/`ab` block, `ih`/`ah` heading section), `:s`, `u`/⌃R undo and redo, and `.`.
- Insert mode: Esc or ⌃[ goes to normal; ⌃C does too (Zed). ⌃W ⌃U ⌃H ⌃O ⌃R ⌃T ⌃D are Vim's, and ⌃A ⌃E ⌃F ⌃B ⌃N ⌃P ⌃K are Cocoa's (§4.2). Every ⌘ shortcut still works.
- Live preview: markers show around the cursor in normal mode as they do around the caret now. Visual mode reveals the selected range.

### 5.5 Web browsing

| Action | Regular | Vim (page not in insert) | Precedent | Notes |
|---|---|---|---|---|
| Back, forward (proposed keys) | ⌘[ ⌘], ⌘← ⌘→ when not in a field | `H` `L`, ⌃O ⌃I | Saf/Chr; Vmm/Tri/qb | Missing today. |
| Reload, hard reload (proposed) | ⌘R, ⇧⌘R | `r`, `R` | Saf/Chr; Vmm/Tri/qb | |
| Stop loading (proposed) | ⌘., Esc | ⌃C | HIG ⌘.; Saf | |
| Address bar (proposed) | ⌘L | `o` (this tab), `O` (new tab), `ge` (edit the URL) | Saf/Chr ⌘L; Vmm `o O ge` | Q5 (⌘L is Add to chat today). |
| Add the page to chat | ⇧⌘L | `<l>aa` | — | |
| Find in page (proposed) | ⌘F, ⌘G ⇧⌘G | `/`, `n` `N` | Saf/Chr; Vmm | |
| Zoom (proposed) | ⌘+ ⌘− ⌘0 | `zi` `zo` `z0` | Chr; Vmm | |
| Scroll | (page's own) | `j` `k` `h` `l`, `d` `u` half page, `gg` `G` | Vmm | Space stays the leader; the page's Space works in passthrough. |
| Link hints, hint into a new tab, copy link | — | `f`, `F`, `yf` | Vmm/Tri/qb `f F`; Vmm `yf` | New: needs a hint overlay (the floating material). |
| Copy URL, copy as Markdown link (proposed) | palette | `yy`, `ym` | Vmm/Tri/qb `yy`; Tri `ym` | `ym` pastes straight into notes. |
| Open the copied URL | — | `p`, `P` | Vmm/Tri/qb | |
| Focus the first input | — | `gi` | Vmm/Tri/qb | |
| Next, previous page; up the URL | — | `]]` `[[`, `gu` | Vmm/Tri | |
| Tab next, previous; close; reopen | (5.2) | `gt` `gT`, `x`, `X` | Vmm | |
| Bookmark page | ⌘D | `<m>d` | Chr/Saf ⌘D | Keep. |
| Save page | ⇧⌘S | `<m>s` | — | Keep. |
| Mark area (proposed key) | palette and toolbar | `<m>m` | — | |
| Passthrough (all keys to the page) | n/a | `i`; Esc leaves; per-site list | Vmm `i`; qb ⌃V; Tri ignore mode | |
| Escape | to the page | leaves insert and blurs the field; cancels hints or find; otherwise to the page; ⇧Esc always to the page | qb `<Shift-Escape>` fake-key | Keeps the Zen and fullscreen-video contract. |
| ⇥ ⇧⇥ | to the page | same | current | Keep. |

### 5.6 Chat

| Action | Regular | Vim | Precedent | Notes |
|---|---|---|---|---|
| Send, newline | ↵, ⇧↵ | insert: same. Normal: ↵ sends | T3 Code | |
| Steer the queued message now | ⇧⌘↵ | same | T3 Code | Keep. |
| Edit the last queued message | ⌥↑ at the start | normal: `<m>q` | T3 Code | |
| Stop the reply (proposed) | ⌘. | ⌃C in normal | HIG ⌘. | |
| New chat | ⌘N in chat | `<l>an` | Zed agent ⌘N | Keep. |
| Previous, next chat | ⌥⌘[ ⌥⌘] (proposed; now ⇧⌘[ ]) | `<l>a[` `<l>a]` | T3 ⇧⌘[ ] | Q7. |
| Chat 1–9 | ⌥⌘1–9 | `<l>a1…9` | T3 (⌘1–9 there) | Keep. |
| Model picker, effort, permissions | ⌥⌘/, ⇧⌘E, ⇧⌘A | `<l>am`, `<l>ae`, `<l>ap` | Zed model selector ⌥⌘/; T3 | Keep. |
| Find in chat | ⌘F ⌘G ⇧⌘G | `/` `n` `N` in the timeline | — | |
| Composer focus, timeline focus | click | `i`/`a` from the timeline; Esc Esc from the composer | Zed panel focus toggle | |
| Timeline: next, previous message; copy (proposed) | ↑ ↓ when focused | `j` `k` (`]m` `[m`), `gg` `G`, `yy` copies the message | Zed `]m` `[m` methods | |
| Attach (`@`), paste | `@`, ⌘V | same | — | |

### 5.7 Code and notebooks

Regular mode keeps the 128 VS Code-style bindings (inventory §1), with these changes:

| Action | Regular | Vim | Precedent | Notes |
|---|---|---|---|---|
| Jump to bracket | ⌃M (proposed; now ⇧⌘\) | `%` | Zed/JetBrains ⌃M; Nv `%` | Frees Split down. |
| Delete lines | ⌃⇧K (proposed; now ⇧⌘K) | `dd` | Sublime Text macOS ⌃⇧K (not verified this session); Nv | Frees Open tabs. |
| Back, forward | ⌃− ⌃⇧− (proposed) | ⌃O ⌃I | VSC, Zed | ⌘[ ⌘] stay indent here. |
| Go to definition, references, hover, rename, code action | F12 (current), ⇧F12, —, F2, ⌘. | `gd`, `grr`, `K`, `grn`, `gra` | VSC; Nv LSP defaults; LV `gd` | `<l>c` code group: `ca`, `cr`, `cf` format, `cd` line diagnostics (LV). |
| Next, previous problem | F8 ⇧F8 | `]d` `[d` | VSC; Nv/Hx `]d` | |
| Toggle comment | ⌘/ | `gcc`, `gc` | VSC; Nv | |
| Language servers, word wrap | ⌥L, ⌥Z | `<l>ul`, `<l>uw` | LV `uw` wrap | ⌥-letters die under AeroSpace; add the leader forms. |
| Format | ⌥⇧F | `<l>cf` | VSC; LV `cf` | |
| Notebook: run cell, run and advance, run and insert | ⌘↵, ⇧↵, ⌥↵ | same; `<m>r` | Jupyter and VSC | Keep. |

### 5.8 Terminal

| Action | Regular | Vim | Precedent | Notes |
|---|---|---|---|---|
| Typing, ⇥, ⌃ keys, Esc | to the shell | to the shell (always insert) | Zed excludes Terminal from Vim contexts | ⌃hjkl, ⌃W and Space go to the shell. |
| Copy, paste | ⌘C ⌘V | same | Terminal.app, iTerm2 | Keep. |
| Clear | ⌥⌘K (proposed; now ⌘K), and ⌃L in the shell | same | Terminal.app ⌘K; Zed ⌘K | Q6: ⌘K should open the palette here too. |
| Terminal-normal scrollback (proposed) | — | ⌃\ ⌃N; then j k ⌃U ⌃D gg G, `/`, `v` `y`, `[[` `]]` prompts; `i` back | Nv terminal mode and OSC 133 `[[ ]]`; Zj scroll mode; tmux copy mode | |
| Pane keys from the terminal | ⌥⌘ arrows, F6, ⌘\ … | same ⌘ layer | Gh | The terminal can't take ⌃hjkl. |
| Workspaces from the terminal | ⌃1–9 (taken from the shell today) | same | — | See Q8. |

### 5.9 Readers: PDF and EPUB

| Action | Regular | Vim | Precedent | Notes |
|---|---|---|---|---|
| Scroll | ↑ ↓, Space ⇧Space, Home End | `j` `k`, ⌃D ⌃U, ⌃F ⌃B, `gg` `G` | zat; Nv | In Vim mode Space is the leader; page by ⌃F. |
| Next, previous page | PgDn PgUp; EPUB → ← | `J` `K` | zat | |
| Go to page (proposed) | ⌥⌘G | *N*`G` | Preview Go to Page ⌥⌘G (from memory, not verified); zat *n*G | |
| Back, forward | ⌘[ ⌘] (PDF now; EPUB proposed) | ⌃O ⌃I, `H` `L` | zat ⌃O ⌃I | zathura's H/L are page top and bottom; here they are history, for consistency (§4.2). |
| Find | ⌘F ⌘G ⇧⌘G | `/` `?` `n` `N` | zat | |
| Zoom | ⌘+ ⌘− ⌘0 | `+` `−` `=`, `zi` `zo` `z0` | zat; Vmm | |
| Fit width, best fit (proposed) | palette | `s`, `a` | zat | |
| Outline and sidebar (proposed) | palette | ⇥ | zat ⇥ index | |
| Follow a link on the page (proposed) | click | `f` hints | zat `f`; Vmm | |
| Copy selection, select all | ⌘C ⌘A | `y` (visual) | — | |
| Highlight selection, Add to chat | menu, ⌘L | `<m>h`, `<l>aa` | — | |
| Dark mode recolor (proposed key) | menu | `<m>c` | zat ⌃R | Not ⌃R: that is redo in Vim text, and one key should keep one meaning. |
| Dual page, EPUB settings | menu | `<m>d`, `<m>,` | zat `d` | |

### 5.10 Artboard, Drawing and Library

Both modes keep the canvases' own keys: the Artboard's 66-action PureRef registry (inventory §3) and Drawing's tldraw tool letters (V H D E A L T N R O G F K Q). They are single-letter and modal by design. Vim mode adds only these:

| Action | Regular | Vim | Precedent | Notes |
|---|---|---|---|---|
| Leader | — | `\` (Space stays hand, focus or pause) | Vim default leader | §4.2. |
| Pane focus and commands | ⌥⌘ arrows | ⌃hjkl, ⌃W | — | No canvas uses ⌃hjkl. |
| Commands | ⇧⌘P | `:` | — | The Artboard's own palette becomes the app palette, scoped to Artboard commands; ⇧⌘P (registry `palette`) keeps working. |
| Keyboard help | ? (current) | ? | tldraw, PureRef | Keep. |
| Arrange optimally | ⌘P (current) | same | PureRef | If ⌘P becomes Commands (Q3), move this to ⌃⌘P. |
| ⌥-letter keys | current | add `\`-leader forms | — | For AeroSpace users. |

The Library's grid and viewer keep their Eagle-style keys and gain `hjkl` for grid moves and `\` as leader.

### 5.11 Tool panes: Files, Outline, Calendar, Graph, Tasks, Feeds, Learn, launcher, palette

| Pane | Regular (current) | Vim adds | Precedent |
|---|---|---|---|
| Files | ↑↓ ←→, ↵ Space open, ⌘A, F2, ⌫, ⌘X ⌘C ⌘V, ⌘Z, ⌘N, Esc | `j k h l`, `gg G`, `−` parent, `%` new note, `d` new folder, `R` rename, `D` trash, `v`/`o` open in a split, `/` filter, `y`/`p` copy and paste files | Zed ProjectPanel (netrw) |
| Outline | ↑↓ ←→, ↵, Space, `/` | `j k h l`, `gg G`, `−` parent, `zo` `zc` | Zed OutlinePanel |
| Calendar | arrows, PgUp/PgDn, Home End, ↵ Space | `h l` day, `j k` week, `H` `L` month, `t` today (proposed) | ours |
| Graph | arrows pan, `+ =` `−` zoom, `0` fit, Esc | `h j k l` pan, `f` hint a node (proposed), ↵ open | zat zoom keys |
| Graph list | ↑↓ ↵ ⇧↵ → Home End PgUp PgDn | `j k`, `gg G`, ⌃D ⌃U | Nv |
| Tasks | `q` quick add, ⌘Z | `j k`, `o` new (proposed), `x` toggle done (proposed) | Nv `o` |
| Feeds | `j k s m o v r ⇧A` (current, Google Reader style) | keep; `gg G` | — |
| Learn | ↵ → Space and letter keys (current) | keep; `j k` | — |
| Launcher (applets) | arrows, Home End, ↵ Space, ⇥ ⇧⇥, Esc | `h j k l`, `/` to the search field | — |
| Palette and pickers | ↑↓ ↵, ⇥ ⇧⇥ kinds, ⌘1–9, Esc | always insert; ⌃N ⌃P also move | Zed `Picker > Editor`; Hx menus |
| Settings dialog | Esc | always insert | — |
| Ribbon | ↑↓ ⇥, ⌥↑↓, ↵, ⇧F10, Esc | `j k` | — |

### 5.12 The leader map (Vim mode)

| Key | Group | Members (proposed) | Precedent |
|---|---|---|---|
| `<l><space>` | quick open | notes and files | LV, Doom |
| `<l>/` | search the vault | | LV, Doom, Hx |
| `<l>,` | open tabs | | LV, Doom |
| `<l>:` | commands | | LV, Doom |
| `<l>?` | keys here | | LV, SM |
| `<l>a` | AI and chat | `aa` add to chat, `an` new, `am` model, `ae` effort, `ap` permissions, `a1–9`, `a[ a]` | LV extras `+ai` |
| `<l>b` | tabs | `bn` new, `bd` close, `bo` others, `br` to the right, `bu` reopen, `bp` keep, `bf` float, `bm` minimize, `bb` last, `b< b>` move | LV |
| `<l>c` | code | `ca` `cr` `cf` `cd` | LV, Doom |
| `<l>e` | Files | toggle; `fe` reveal | LV, AN, NC, LuV |
| `<l>f` | find | `ff` files, `fr` recent, `fb` bookmarks | LV, AN, NC |
| `<l>m` | this applet's menu | per applet (5.4–5.10) | SM, Doom localleader |
| `<l>n` | notes | `nn` new, `nN` options, `nd` daily, `nt` template | Doom `SPC n` |
| `<l>o` | open an applet | `oa` launcher, `ob` browser, `oc` calendar, `ot` terminal, `og` graph, `oT` tasks, `of` feeds, `ol` Learn | Doom `SPC o` |
| `<l>q` | quit | `qq` | LV, Doom |
| `<l>s` | search | `sg` vault, `sh` history, `sb` web bookmarks, `ss` outline, `sk` keys, `sm` minimized tabs | LV, KS |
| `<l>u` | toggles | `uz` zen, `uw` wrap, `ub` dark/light, `ul` language servers, `ur` ribbon (Vim mode itself is toggled from the palette only) | LV, AN |
| `<l>w` | panes (= ⌃W) | every ⌃W key, plus `wm` maximize, `wf` float, `wr` resize mode, `we` edit layout, `wt` toggle split, `wd` close pane, `wR` reset | LV proxy, Doom, SM |
| `<l>x` | problems | `xx` list | LV |
| `<l><tab>` | workspaces | `1–9`, `]` `[`, `<tab>` last, `n` new, `r` rename, `d` delete, `m` move tab to | LV, Doom `SPC TAB` |

---

## 6. Open questions for Macklin

**Decided 2026-11-03** (recorded in [product-design.md](../product-design.md) → Keymaps): 1 app-wide; 2 Space with `\` as backup; 3 ⌘P/⇧⌘P Commands, ⌘O Quick open; 4 ⇧⌘T reopens; 5 ⌘L address bar, ⇧⌘L add to chat. On 8, Macklin runs no window manager today and may adopt one, so the defaults stay clear of ⌥+letter and Hyper (⌃⌥⇧⌘). The same day he took the recommendation on 6, 7 and 9–13, so every question here is decided.

1. **How far does Vim mode reach?**
   - App-wide modal layer: normal-mode keys in browser, readers, Files and the rest (Zed, Logseq-like).
   - Text only: the note body, composer and code (Obsidian, VSCodeVim).

   *Recommendation: app-wide.* Without it, Vim users still need the mouse or ⌘ chords between panes, and VSpaceCode's existence shows people add it anyway.
2. **Leader key.** *Recommendation: Space, with `\` as an alternative that works in canvases and media.* The alternative is to make Space a "tap = leader, hold = pan" key in Drawing and Artboard. That is neater, but timing-dependent.
3. **The palette and ⌘P.** Keep ⌘K as search-everything (confirmed). Should ⌘P open Commands (Obsidian), Quick open (VS Code, Zed), or both ⌘P and ⇧⌘P as Commands with ⌘O as Quick open? *Recommendation: ⌘P and ⇧⌘P → Commands, ⌘O → Quick open.* This matches Obsidian, which the notes behaviour copies, while keeping VS Code's ⇧⌘P. A related choice: with ⌘K taken, Insert link goes to ⌥⌘K and paste-over-selection.
4. **⇧⌘T.** Insert template (the README records this as deliberate) or reopen closed tab (Safari, Chrome, VS Code, Zed, Obsidian, Logseq). *Recommendation: reopen*, with Insert template moving to ⌥⇧⌘T and `/template`.
5. **⌘L in the browser.** Today it attaches the page to chat. *Recommendation: ⌘L focuses the address bar in browser tabs (every browser), and ⇧⌘L adds the page to chat there;* ⌘L stays Add to chat everywhere else (Cursor's key).
6. **⌘K in the terminal.** Clear (Terminal.app, Zed) or the palette (consistency). *Recommendation: the palette*, with Clear on ⌥⌘K and the shell's ⌃L.
7. **⇧⌘[ ⇧⌘].** These are next and previous tab everywhere (Safari, VS Code, kitty, WezTerm, Ghostty), but previous and next chat inside a chat (T3 Code). *Recommendation: tabs everywhere; chats on ⌥⌘[ ⌥⌘].* This gives up T3 parity on two keys.
8. **Workspace keys and macOS.**
   - ⌃1–9 collide with Mission Control's Desktop N when Macklin turns that on, and take ⌃digits from the shell.
   - ⌃⌥E/Q collide with Rectangle's recommended preset.

   *Recommendation:* keep ⌃1–9 (the same meaning as macOS desktops, so a user picks one or the other). Add ⌃⇧1–9 to move a tab. Keep ⌃⌥E/Q, but let it be turned off. Does Macklin use Rectangle, AeroSpace or yabai today? The answer changes this.
9. **Pane keys in regular mode.** ⌥⌘ arrows focus, ⌃⌘ arrows resize and ⌥⇧⌘ arrows swap (Ghostty conventions) are recommended. Two consequences:
   - In Code, ⌥⌘↑↓ stay Add cursor (VS Code), so up and down focus from Code needs F6 or ⌃W.
   - ⇧⌘W closing a whole pane differs from Safari's ⇧⌘W (close window).

   Acceptable?
10. **Remapping.** The Sept 22 decision makes Hotkeys a reference with no remapping. With two keymaps, should there be a user keymap file? *Recommendation: yes, a `keymap.json` in Zed's shape* (`[{ "context": "…", "bindings": { "ctrl-w h": "pane::FocusLeft" } }]`) that overrides either mode. Hotkeys becomes a generated, searchable list per mode.
11. **Escape in the browser in Vim normal mode.** *Recommendation: the app takes Esc only when it has something pending* (a key sequence, hints, find, insert mode), and otherwise passes it to the page; ⇧Esc always goes to the page. The alternative, where the app always takes Esc, breaks "Escape stays the page's" for fullscreen video.
12. **Insert-mode ⌃ keys.** Use the hybrid in §4.2 (Vim's ⌃W ⌃U ⌃O ⌃R, Cocoa's ⌃A ⌃E ⌃K), or follow Zed fully (Vim's ⌃E ⌃K too)? *Recommendation: hybrid.*
13. **Terminal escape hatch.** ⌃\ ⌃N (Neovim) or Esc Esc (kickstart). *Recommendation: ⌃\ ⌃N*, because Esc Esc breaks Vim and other TUIs inside the terminal.

## 7. Sources

All links are in the sections above. Repository revisions are in [Pinned revisions](#pinned-revisions). Web pages were retrieved on 2026-11-03:
- [Apple HIG: Keyboards](https://developer.apple.com/design/human-interface-guidelines/keyboards) and its data endpoint `developer.apple.com/tutorials/data/design/human-interface-guidelines/keyboards.json`;
- [Mac keyboard shortcuts](https://support.apple.com/en-us/102650);
- [Window tiling shortcuts](https://support.apple.com/guide/mac-help/mchl9674d0b0/mac);
- [Work in multiple spaces](https://support.apple.com/guide/mac-help/work-in-multiple-spaces-mh14112/mac);
- [Text System Defaults and Key Bindings](https://developer.apple.com/library/archive/documentation/Cocoa/Conceptual/EventOverview/TextDefaultsBindings/TextDefaultsBindings.html);
- [Safari shortcuts](https://support.apple.com/guide/safari/keyboard-and-other-shortcuts-cpsh003/mac);
- [Chrome shortcuts](https://support.google.com/chrome/answer/157179);
- [Arc help centre search](https://resources.arc.net/hc/en-us/search?query=keyboard+shortcuts) (release notes only; the shortcut article is gone).

Star counts were read with `gh api repos/<owner>/<repo>`. The i3/sway sample came from `gh api search/repositories?q=topic:i3wm+topic:dotfiles&sort=stars` and the same query with `topic:sway`.
