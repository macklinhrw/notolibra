# Terminal applet

Requested October 2, 2026: "add a terminal applet similar to how t3code does it, and we can directly add terminal context to chat by highlighting or just using @ to include entire terminal context". It follows T3 Code at [`5cc99e1`](https://github.com/pingdotgg/t3code/tree/5cc99e1c23980d7995a13c47f969b47cb68ed1be): `apps/server/src/terminal/Manager.ts` and `NodePtyAdapter.ts` for the shells, and `ThreadTerminalDrawer.tsx`, `lib/terminalContext.ts` and `TerminalContextInlineChip.tsx` for the view and its chat context. T3 draws terminals with a WebAssembly build of Ghostty; this app uses xterm.js.

## Using it

- **Opening.** Choose Terminal in the applet launcher (New tab, ⌘T), or add it to the ribbon (hidden by default). From the ribbon it opens below the documents, like T3's terminal drawer, and focuses the open terminal if there is one. From a new tab it replaces that tab, which is how to open more than one; "New terminal" in the terminal's context menu adds another tab beside it. Terminals are named Terminal, Terminal 2 and so on.
- **The shell** is your login shell (`$SHELL -l`), so PATH and your profile apply even when the app was opened from the Dock. It starts in the vault folder, with `TERM=xterm-256color`, `COLORTERM=truecolor` and this app's Electron and test variables removed from its environment.
- **Vim mode** (November 3, 2026): the terminal stays in insert, and ⌃\ ⌃N enters terminal-normal: scrollback motions, `/` search, `v` `V` `y`, `[[` `]]` between OSC 133 prompts, `w` `b` `e` `W` `B` `E` word motions, `i` back to the shell; the pane's badge shows the mode ([keymaps.md → The terminal](keymaps.md#the-terminal)).
- **Keys.** ⌘C copies a selection, ⌘V pastes and ⌘K clears. Other ⌘ shortcuts (⌘L, ⌘W, ⌘T) go to the app. Web links in the output open in the browser, whole even when the terminal wraps a long one over several rows (October 27, 2026; clicking the second row of Jupyter's token URL opened only that part). When the shell exits, any key starts a new one.
- **Web pages programs open** go to the app's browser too: `open <url>`, and anything that reads `$BROWSER` (`gh`, Vite's `--open`, Python's `webbrowser`) or runs macOS's `open` (Node's `open` package, Go's `pkg/browser`). The shell gets `BROWSER` and an `open` wrapper first on `PATH` (for zsh, placed before the first prompt, after `/etc/zprofile` and your startup files); both send the URL to a socket of the terminal's own. `$BROWSER` also takes local pages (`file://`): `jupyter notebook` opens its server through a redirect page in Jupyter's runtime folder, which went to the system's default app until October 27, 2026. `open` with anything other than one http(s) URL is macOS's own. Programs that call Launch Services directly (Rust's `webbrowser`, AppleScript's `open location`) still use the system browser (`native/crates/app/src/terminal/browser.rs`).
- **Closing and restarting.** Closing a terminal's tab ends its shell. A terminal that is only hidden keeps running. When the app quits, each terminal's screen is saved in app data (`terminals/<id>.txt`) and shown again under "[Restored from the last session]", above a new shell; the old processes don't survive a restart.

## Terminal context in chat

- **Selection.** Selecting output shows "Add to chat ⌘L" beside it, as T3's selection menu does: below the last selected line when there is room, otherwise above the first, and in the pane's top-right corner when the selection fills the view. It never covers the selection (fixed October 2, 2026; it first appeared at the pointer, over the selected text), and it follows the selection when the terminal scrolls. It adds a chip such as "term Terminal lines 12–20" to the current chat. The selected text is fixed when added. Line numbers count from the top of the terminal's scrollback.
- **The whole terminal.** Type `@` in the composer: open terminals are listed first. The chip is live, like a note: the last 400 lines (up to 40,000 characters) are captured when the message is sent, with the shell's working directory. ⌘L in a terminal with nothing selected adds the same chip, and the context menu has "Add terminal to chat".
- **What the agent receives.** The output is read from the main process's copy of the screen, so it's plain text: colours, cursor movement and other escape codes are gone, and wrapped lines are joined. Each chip becomes a `<context kind="terminal">` or `kind="terminal-selection"` entry in the message's envelope. A terminal closed before sending is marked as closed.
- Clicking a terminal chip, in the composer or a sent message, goes to that terminal while it is open. Conversation notes quote terminal selections as code under a `[!quote]` heading naming the terminal.

## How it works

- `electron/terminal-service.ts` runs each shell with node-pty and feeds its output into a headless xterm (`@xterm/headless`). That copy gives a pane its screen back when it reattaches, through `@xterm/addon-serialize`, and gives chat plain text. Output reaches the window in batches every 8 ms. Each chunk has a sequence number, so output arriving while a pane loads its snapshot isn't drawn twice.
- The layout ends shells whose panes it no longer contains (`retain`, called when the layout is saved).
- node-pty is native. It is left out of the main-process bundle and shipped unpacked from the app archive (`asarUnpack`). Its `spawn-helper` loses its execute bit when npm installs it, so the build and the service both restore it, as T3's adapter does.
- `src/terminal/TerminalPane.tsx` draws the terminal with xterm.js in the theme's note colours, fits it to the pane and registers its selection for ⌘L.

## The bottom row cut off (October 3, 2026)

Once output reached the bottom, the prompt line was partly off screen. xterm's fit addon sizes the terminal from its container's height and subtracts only the terminal's own padding. The padding sat on the container, and with border-box sizing it counted as usable height, so the terminal often got a row more than fit. The padding is now on the terminal itself. `npm run test:terminal` fills the screen and checks that the last row ends inside the pane at five window heights. At 873 px the old layout overran by 5 px.

## Validation

- `npx vitest run tests/terminal-service.test.ts` — a real `/bin/sh` in a vault folder: plain-text capture with the working directory, reattaching with the last chunk included, saving on quit and restoring, retain, and the cleaned environment.
- `npm run test:terminal` — the desktop app with a fake Codex: a Python block coloured in the editor; the Terminal applet from a new tab; a shell in the vault; "Add to chat" for a selected line, placed below it, and above a selection on the last row; `@` for the whole terminal; the prompt's plain-text output and working directory; ⌘L with no selection; and a chip going back to its terminal.
