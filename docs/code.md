# Code applet

**Requested October 14, 2026.** Macklin asked for "a new applet … use tessera as the basis … create it as a code editor in the app". He wanted links to code files to open in it by default, with a toggle in settings, and new code files (for example, for the coding interview prep course) to save to a new folder in the vault. It should "support language servers for major languages as well as syntax highlighting".

**Code** (New tab → Applets → System, or the ribbon, hidden by default) edits the vault's code files.

## Using it

- **Opening files.** Wiki links, Markdown links and `file:` links to code files open in a Code tab, as do clicks in Files. Code files are `.py`, `.ts`/`.tsx`, `.js`, `.java`, `.c`/`.h`, `.cpp`/`.hpp`, `.go`, `.rs`, `.json`, `.css`, `.sh` and the related extensions in `src/code/common/languages.ts`. Settings → Code → **Open code files in the Code applet** (on by default) turns this off; links then open code files in the system's default app, as other attachments do. Shell scripts are only revealed in Finder, since opening one could run it. HTML files keep opening in the browser.
- **The start page.** Opening the applet without a file shows a start page. It has:
  - a **New file** form (a name and a language), which creates the file in the **Code folder** (Settings → Code, default `Code`). A name may include subfolders (`Interview Prep/two_sum`). The language's extension is added, and the file starts from the language's template: `main` for Java, C, C++, Go and Rust, and a strict-mode header for shell. An existing file is never replaced.
  - the code files in the Code folder, then the code files elsewhere in the vault.
- **Saving.** Edits autosave as notes do: 400 ms after typing settles, and at least every 2.5 s while it doesn't. They also save when the tab closes, before file operations, and when the app quits. The status bar shows Saved or Unsaved. A file changed on disk while the tab has unsaved edits is a conflict: autosave stops, and a banner offers **Load disk version** or **Keep my edits**. A clean file takes changes from disk silently, and only the changed span is replaced, so the cursor stays put.
- **Line endings and indentation.** Each file keeps its own line endings (CRLF stays CRLF). Indentation follows what the file already uses (tabs, or the commonest step of spaces), else the language's default: 4 spaces for Python, Java, C, C++ and Rust; 2 for TypeScript, JavaScript, JSON, CSS and shell; tabs for Go.
- **Status bar.** It shows the cursor's line and column, the indentation, the language, problem counts, the language server's state and whether the file is saved. Clicking the server opens Settings → Code.

## Editing

| Keys | What they do |
| --- | --- |
| ⌥-click, ⌘⌥↑/↓, ⌘D | Add a cursor; add the next occurrence of the selection. Esc goes back to one cursor. |
| ⌃Space | Completion. It also opens while you type a name, and on the server's trigger characters such as `.`. ↑/↓ choose, ↩ or ⇥ accept. |
| ⌃⇧Space | Signature help. It also opens on `(` and `,`, with the current parameter in bold. |
| ⌘F, ⌥⌘F | Find, and find and replace. ↩/⇧↩, F3 or ⌘G step through matches. ⌥⌘C, ⌥⌘W and ⌥⌘R toggle match case, whole word and regular expression. |
| ⌘/ | Toggle line comments, or block comments in CSS and HTML. |
| ⇥, ⇧⇥ | Indent or outdent the selected lines. |
| ⌥↑/↓, ⇧⌥↑/↓, ⇧⌘K, ⌘↩ | Move lines, copy lines, delete the line, insert a line below. |
| ⇧⌥F | Format the document with the language server. |
| F12, ⌘-click | Go to definition. It opens other vault files in a Code tab; for a file outside the vault, a notice names it. |
| ⌘Z, ⇧⌘Z | Undo and redo this pane's own edits. |

- **Typing.**
  - Brackets and quotes close themselves. Typing the closer steps over it, and Backspace removes an empty pair.
  - ↩ keeps the indentation. It adds a level after an opening bracket or a Python `:`, and puts a closing bracket on its own line.
  - A closing bracket typed on an empty line lines up with its opener.
- **Language features.**
  - Problems are underlined, and hovering one shows it with the server's description.
  - Completion falls back to words in the file when the language has no server running.
  - The bracket pair at the cursor is highlighted.
- **Shortcuts.** The app's shortcuts (⌘S, ⌘W, ⌘T, ⌘K, ⌘N, ⌘L, ⌘, and the rest) keep their meanings in a Code tab.

## Code in chat

Requested October 14, 2026, when `@` in chat didn't list the open code file.

- **Attaching a whole file.** Type `@` in a chat's composer: code files are listed with notes and documents, open ones first and marked Open. The chip (`code two_sum.py live`) is live, like a note's. The file's text is captured from the code host when the message is sent, so edits the applet hasn't saved yet are included and marked as such. Text over 40,000 characters is truncated.
- **Quoting lines.** ⌘L in a Code tab quotes the selected lines (`code two_sum.py lines 3–7`). With nothing selected, it attaches the whole file.
- **Where they go.**
  - The agent receives each chip as a `<context kind="code">` or `<context kind="code-selection">` entry with the path, the language and the line range.
  - Clicking a selection's chip opens the file at its first line.
  - Conversation notes quote selections as fenced code in the file's language.
- **Links in replies.** Links in the agent's replies to vault code files (`[[Code/two_sum.py]]`, or a cited `two_sum.py:12` or `#L12`) open in the Code applet at that line.

## Language servers

| Language | Server | Where it comes from |
| --- | --- | --- |
| TypeScript, TSX, JavaScript | TypeScript 7 (`tsc --lsp`) | Built in |
| Python | Pyright | Built in, run by Electron as Node |
| Go | gopls | `go install golang.org/x/tools/gopls@latest` |
| Rust | rust-analyzer | `rustup component add rust-analyzer` |
| C, C++ | clangd | Xcode Command Line Tools, or `brew install llvm` |
| Java | Eclipse JDT LS | `brew install jdtls` |

- **Finding servers.** The host reads the login shell's PATH once, because an app opened from the Dock has a minimal one. It also checks the usual folders (`~/go/bin`, `~/.cargo/bin`, Homebrew). A rustup stub without the rust-analyzer component counts as missing.
- **Settings.** Settings → Code lists each server, whether it was found, and the command that installs it.
- **Project roots.** Each server runs once per project root: the nearest folder above the file with that language's project file (`pyproject.toml`, `go.mod`, `Cargo.toml`, `tsconfig.json`, `package.json`, `compile_commands.json`, `pom.xml` and similar), else the file's own folder. It is never the whole vault, which may be a large notes folder.
- **Lifecycle.** A server starts with the first file it covers. It is stopped a minute after the last such file closes, and restarted after a crash (up to three times in five minutes).
- **JSON, CSS, HTML and shell** have highlighting but no server.

## How it works

The applet is Tessera (`~/Programming/tessera`, Macklin's minimal IDE; its `docs/architecture.md` explains each decision) fitted into Second Brain. Tessera had no commits when it was ported, so the source used is identified by content: SHA-256 of its `src`, `extensions` and styles listing is `3b045360c37a396567a02ba91b0158d0af4ec7cecd39bdb72e72d3c07161f3b5` (October 14, 2026).

```
 main process                 hands out ports (electron/code-hosts.ts); never in the data path
     │ MessagePort per window
     ├── window ── syntax worker (tree-sitter, src/code/syntax.worker.ts)
     │      each open code file is a CRDT replica (src/code/documents.ts); editors in src/code/editor
     └── code host (utility process, electron/code-host.ts) ── language servers
            the vault's code files: autosave, conflicts, disk changes (electron/code/documents.ts)
```

- **Kept from Tessera:**
  - the operation-based CRDT text buffer, in which every pane is a replica (`src/text`, shared with the note editor since October 14, 2026: [note-merging.md](note-merging.md));
  - the RPC protocol with end-to-end cancellation (`src/code/common/rpc.ts`);
  - the DOM editor with EditContext input and anchored multi-cursor selections;
  - the headless host that owns files and language servers;
  - tree-sitter highlighting in a worker;
  - focus-path keybindings.

  Two panes on one file share the window's replica and edit it together.
- **Changed for Second Brain:**
  - Files are vault-relative paths, checked like the vault service checks them (visible, inside the vault, no links).
  - The host autosaves and detects conflicts instead of saving only on ⌘S.
  - Writes go through a temporary file and a rename, and keep the file's permissions.
  - The host watches only the folders of open files, not the whole vault.
  - Keys are dispatched from the pane, not the window, so the app's shortcuts (⌘W, ⌘T, ⌘K, ⌘S and the rest) keep working.
  - Colours come from the app theme.
  - Tessera's extension host, demo agent, workbench and settings files were left out.
- **The vault.**
  - The vault watcher sees code files being created and removed, which keeps Files current, but ignores their saves. The code host owns those, so autosave never rescans the vault.
  - Code files are not indexed for search.
  - Before a file operation or quitting, the app's autosave asks the code host to flush. That hook may now return a promise, which autosave awaits.
- **Packaging.** TypeScript and Pyright are runtime dependencies, unpacked from the app archive (`asarUnpack`) so they can be executed. Tree-sitter grammars are build-time dependencies: Vite copies their `.wasm` files into `dist`.

## Engineering defaults (open for review)

- Code files autosave, like notes. ⌘S saves at once.
- The Code folder defaults to `Code` at the vault root.
- New files start from a minimal template per language. Python starts empty.
- HTML files keep opening in the browser.
- **Not included:**
  - running code;
  - a debugger;
  - rename-symbol across files, find references and code actions;
  - search over code files;
  - soft wrap;
  - folding;
  - a minimap;
  - definitions outside the vault (a notice names the file instead);
  - completion item resolve. Servers that only send documentation or auto-imports on resolve show less.

## Validation

- `npx vitest run tests/code-host.test.ts` covers:
  - autosave timing and CRLF;
  - the 2.5 s cap while typing;
  - disk reloads, conflicts and both resolutions;
  - saving on close;
  - path checks;
  - indentation detection;
  - file creation from templates;
  - link resolution.
- `npx vitest run tests/code-lsp.test.ts` drives a scripted language server through:
  - capability gating;
  - incremental and full sync;
  - pushed and pulled diagnostics;
  - completion conversion, including edits made while a request is in flight;
  - cancellation;
  - crash and restart;
  - stopping when idle;
  - project roots.
- `npx vitest run tests/code-lsp-real.test.ts` runs the real servers: bundled Pyright and TypeScript (diagnostics, completion, hover, definition, signature help), plus gopls and clangd when installed.
- `npx vitest run tests/code-editor.test.ts` covers the editor's logic:
  - snippets;
  - completion ranking;
  - auto-closing pairs;
  - indentation;
  - comments;
  - line moves;
  - find;
  - format edits;
  - bracket matching.
- `npx vitest run tests/code-chat.test.ts` covers the chat records' prompt projection, chips, IPC decoding, cited lines and the host's snapshot of unsaved text.
- `npx vitest run tests/code-syntax.test.ts` loads every grammar and its composed query, and checks captures in a sample of each language, including UTF-16 offsets after an emoji.
- `npm run test:code`, in a hidden window, covers:
  - the start page, from New tab;
  - creating a Python file and typing into it;
  - auto-closing brackets and indentation, checked against the autosaved bytes on disk;
  - tree-sitter colours;
  - Pyright starting, a type error underlined and counted, and `os.pa` completing to `path`, ranked first;
  - ⌘/ and find;
  - a wiki link opening a code file;
  - ⌘L on a selected line, then `@` listing the open file, with both chips arriving in the prompt (path, language, lines and the editor's text);
  - Settings → Code listing the servers.

  It also passes against the packaged app (`SECOND_BRAIN_APP=…/Second Brain.app/Contents/MacOS/Second Brain`), where Pyright runs from `app.asar.unpacked`.
- **Not tested here:** jdtls (not installed) and rust-analyzer (only rustup's stub is installed). Their configuration follows the servers' documentation.
