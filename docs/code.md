# Code applet

**Requested October 14, 2026.** Macklin asked for "a new applet … use tessera as the basis … create it as a code editor in the app". He wanted links to code files to open in it by default, with a toggle in settings, and new code files (for example, for the coding interview prep course) to save to a new folder in the vault. It should "support language servers for major languages as well as syntax highlighting".

**Code** (New tab → Applets → System, or the ribbon, hidden by default) edits the vault's code files.

## Using it

- **Opening files.** Wiki links, Markdown links and `file:` links to code files open in a Code tab, as do clicks in Files. Code files are `.py`, `.ts`/`.tsx`, `.js`, `.java`, `.c`/`.h`, `.cpp`/`.hpp`, `.go`, `.rs`, `.json`, `.css`, `.sh` and the related extensions in `src/code/common/languages.ts`. Settings → Code → **Open code files in the Code applet** (on by default) turns this off; links then open code files in the system's default app, as other attachments do. Shell scripts are only revealed in Finder, since opening one could run it. HTML files keep opening in the browser.
- **The start page.** Opening the applet without a file shows a start page. It has:
  - a **New file** form (a name and a type), which creates the file in the **Code folder** (Settings → Code, default `Code`). A name may include subfolders (`Interview Prep/two_sum`). Since October 31, 2026 the name decides: any extension typed is kept (`Cargo.toml`, `init.lua`), and the type menu shows it; choosing another type rewrites the extension, and **No extension** drops it (`Makefile`). A name without an extension gets the menu's type (remembered). The menu lists every language Code knows; a line under the form shows the path that will be created. The file starts from its language's template if it has one (`main` for Java, C, C++, Go and Rust, a strict-mode header for shell), else empty. A created file of a type Code doesn't list opens in Code as plain text and appears on the start page from then on (through Recent). An existing file is never replaced. Before, the menu offered nine languages and always added its extension (`x.js` as TypeScript became `x.js.ts`).
  - since October 31, 2026 (native app), a layout after the Books library: a sidebar with Go to folder, **Home**, **Recent** and the folders that hold code as a tree (chains folded, sort prefixes hidden, file counts), and Code settings at its foot. **Home** has the New file form, Recent (eight files, last opened in Code or edited), the top folders as tiles (file and folder counts, main languages, last edit) and files outside any folder. **Recent** lists every file, newest first. A **folder** shows its trail, its folders as tiles and its files, by Name or Edited; its New file button creates there. **Search** looks through names and paths in the folder shown, else everywhere. JSON files and build output (`node_modules`, `target`, `build`, `_build`, `dist`, `out`, `__pycache__`, `venv`, `site-packages`, `vendor`, `coverage`) are hidden unless **Show data and build files** is on. Before, the page listed the Code folder's files, then every other code file in the vault.
  - since November 7, 2026 (native app; Macklin asked for a way back to the home page and for recent and bookmarked folders and files in its sidebar): an open file's status bar starts with a **Code home** button (a notebook's toolbar too). It turns the tab back into Code home, showing the file's folder; Back returns to the file. A file with unsaved edits keeps its tab and Code home opens or shows beside it, since saving stays ⌘S's. The sidebar has **Bookmarks** (folders, then files, in the order added) and **Recent folders** (five: folders shown on the page or holding a file last opened in Code) between Recent and the folder tree. A folder or file is bookmarked with the bookmark button its row shows on hover (in the sidebar and the lists), the one beside a folder's title, or the one in an open file's status bar; the same button removes it. Bookmarks are kept per vault in the support folder (`code-bookmarks.json`), visited folders in `code-recent-folders.json` (twenty at most); a bookmark whose folder or file is gone isn't shown.
- **Saving.** Edits autosave as notes do: 400 ms after typing settles, and at least every 2.5 s while it doesn't. They also save when the tab closes, before file operations, and when the app quits. The status bar shows Saved or Unsaved. A file changed on disk while the tab has unsaved edits is a conflict: autosave stops, and a banner offers **Load disk version** or **Keep my edits**. A clean file takes changes from disk silently, and only the changed span is replaced, so the cursor stays put.
- **Line endings and indentation.** Each file keeps its own line endings (CRLF stays CRLF). Indentation follows what the file already uses (tabs, or the commonest step of spaces), else the language's default: 4 spaces for Python, Java, C, C++ and Rust; 2 for TypeScript, JavaScript, JSON, CSS and shell; tabs for Go.
- **Status bar.** It shows the cursor's line and column, the indentation, the language, problem counts, the language server's state and whether the file is saved. Clicking the indentation ("Spaces: 4") opens a menu: indent with spaces or tabs, the size (2, 3, 4 or 8), go back to what the file uses, or convert the whole file's indentation to the chosen one (one undo step). The choice lasts while the file is open; reopening detects it from the text again. Clicking the server turns language servers off (or, while off, back on); a server that is missing or stopped opens Settings → Code instead. The terminal button at its right end opens a new terminal tab beside the file, its shell starting in the file's folder.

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

## Native editor (October 30, 2026)

The native app's Code applet (`native/crates/app/src/code`) has everything above, and more of what VS Code, Zed and Sublime Text do. Requested October 30, 2026: "at least get it to the level where it can function as a good code/text editor just like sublime" ([product design](product-design.md)).

**What it shows**
- **The cursor's line** is shaded, gutter included.
- **Indentation guides** at every level; the block around the cursor has the brighter one.
- **Occurrences:** other places the word at the cursor appears (as a whole word), or the selected text on one line, are shaded.
- **Problems:** a smooth wavy underline, red for errors, yellow for warnings, the accent colour for information; three dots under a hint's start. Code the server tags as unused is faded instead, and deprecated code is struck through.
- **The scrollbar** marks problems, find matches and cursors along the whole file. Drag its thumb, or click the track to jump there. Long lines get a horizontal scrollbar; ⇧ with a mouse wheel scrolls sideways.
- **The hover** lists each problem at the pointer with its severity icon, its message (line breaks kept) and its source and rule (`Pyright (reportX)`), then the server's docs (below). It stays open while the pointer moves onto it and scrolls when long. Timing follows VS Code and Zed (their defaults, October 31, 2026): it shows after the pointer rests on a character for 300 ms (the server is asked at 150 ms), never on blank space past a line's end; a showing hover stays while the pointer is in its word, on it, or heading for it, and otherwise waits 300 ms before it closes, after which the word under the pointer waits its own 300 ms; typing closes it.
- **While typing** (October 31, 2026; research in [typing feedback](research/typing-feedback.md)): squiggles move with the text and go when their text is deleted. New problems at the word being typed wait until typing pauses for 500 ms, or until the word ends (a space, bracket or other punctuation), the cursor leaves it, or the file is saved; problems elsewhere, and fixed ones going away, show at once, and the gutter, scrollbar and counts show the same set. A late answer for an older version than one already shown is dropped. Suggestions open 60 ms after a name is typed (not one starting with a digit, and not inside strings or comments); a server's trigger character opens them at once (never a space, tab or newline); other punctuation closes them. Backspace never opens them, and deleting the word closes a list that typing opened (⌃Space's and a trigger character's stay); a list typing opened closes when nothing matches. Escape keeps them closed for the rest of that word (⌃Space, a trigger character or a new word reopens them). The parameter hint waits 120 ms after its trigger or an edit, and hides while the suggestions show. Neither ever covers the line being typed: each opens below the line, or above it when the window has more room there (measured in the window, so a notebook cell near the bottom opens upward), held at the line's edge, with its list and docs shrinking to fit; above the line, the suggestions stay next to the word and their docs go beyond them.
- **Docs** (October 31, 2026; design B, Quick Help, of [round 1](design/hover/round1.html); research in [hover docs](research/hover-docs.md)): every server's docs are lifted into one structure (`native/crates/hover_docs`), whatever its doc convention (Python's reST, Google, NumPy and Epytext docstrings as ty and Pyright send them, JSDoc from TypeScript, Go doc comments, Doxygen from clangd, rustdoc, Javadoc), and drawn the same way (`code/docs_view.rs`): the declaration in a band in the editor's font and colours; a Deprecated banner; the summary a little larger; the rest of the prose; then labelled sections (Parameters, Returns, Raises, Example, See also…) as a label column beside their content, parameters as name, a type chip and their description, examples as code cards with Copy. Math is drawn: display formulas (reST's `.. math::`, as ty sends them) by the app's KaTeX, as notes draw them; inline math (`:math:`) as Unicode in the line (`outᵢ ∼ 𝒩(0, ½)`), or as TeX source when it has no Unicode form. reST named links (`` `name`_ `` with a `.. _name: url` target) become links, and a docstring's first line repeating the call (PyTorch's) goes, since the band shows the signature. Links can be clicked: web pages open in a browser tab beside the pane, vault files at their line, files outside the vault say where they are. The hover's footer has Go to definition (F12), the online docs when the server links them, what provides the name (a C header), and Expand, which shows the whole doc in a large dialog (larger type, scrolling inside the window's height; Escape closes it). The completion list shows the selected item's docs beside it (under it in narrow panes), asking the server for them when it sent none (`completionItem/resolve`); deprecated items are struck through. The parameter hint shows the active parameter's docs, then the function's.

**Folding and wrapping**
- **Folding** follows indentation: a line whose next non-blank line is indented deeper heads a block, to the last line before the indentation comes back (so a closing bracket's line stays shown).
  - The gutter shows arrows while the pointer is over it; click one to fold or open the block.
  - A folded line ends in ⋯, which opens it when clicked.
  - Moving the cursor into a fold, or an edit there, opens it. ↑/↓ skip folded lines.
- **The language menu** (October 31, 2026): the status bar's server name (`ty ▾`), and the same menu in a notebook's toolbar beside the kernel, turns Language servers (⌥L) and Suggestions as you type on or off, and opens Settings → Code. With suggestions off, the list opens only on ⌃Space (Settings → Code → Suggestions as you type). The switch covers the file's own words too, which are what the list offers while servers are off; the menu's check shows the setting itself, not combined with the servers switch.
- **Language servers** (⌥L, the language menu, or Settings → Code → Use language servers; on by default) can be turned off for a plain editor: every server stops, and open files lose completion, problems, hover and go to definition until they are turned back on. Syntax colours stay.
- **Word wrap** (⌥Z, or Settings → Code → Wrap long lines; off by default) breaks lines at the view's width after spaces and punctuation, and draws the continuations at the line's indentation. Home and End go to a wrapped row's start and end first.

**Keys added**

| Keys | What they do |
| --- | --- |
| ⌘C, ⌘X with nothing selected | Copy or cut the whole line. Pasting it puts it above the cursor's line. |
| ⌘V | Several lines pasted where the line is blank before the cursor take the cursor's indentation, keeping their shape. |
| ⌥⌘[, ⌥⌘] | Fold the block around the cursor; open it. |
| ⇧⌥⌘[, ⇧⌥⌘] | Fold every block; open them all. |
| ⌥Z | Word wrap on or off. |
| ⌥L | Language servers on or off. |
| F8, ⇧F8 | The next (previous) problem, shown under the cursor until it moves or Esc. Clicking the status bar's problem count does the same. |
| ⌃G | Go to a line: `42`, or `42:7` for a column. Esc goes back. |
| ⇧⌘L | Select every occurrence of the selection, or of the word at the cursor. |
| ⌘U | Undo the last cursor or selection change. |
| ⌃⇧⌘→, ⌃⇧⌘← | Expand the selection (word, string, bracket contents, brackets, lines, file); shrink it back. |
| ⇧⌘\ | To the matching bracket, or the end of the enclosing pair. |
| ⇧⌥I | A cursor at the end of each selected line. |
| ⇧⌥-drag | Column selection. |
| ⌘J | Join the next line (or the selected lines) with one space. |
| ⌃T | Swap the characters around the cursor. |
| ⌘⌫, ⌃K | Delete to the indentation (then the line's start), or to the line's end. |
| ⌥⌦ | Delete the word to the right. |
| ⌃⌥←/→ (with ⇧ to select) | Move by parts of camelCase and snake_case names. |
| ⌘], ⌘[ | Indent or outdent the lines. |
| F5 | Sort the selected lines. |
| ⌃⇧U, ⌃⇧L | Upper or lower case (the word at the cursor when nothing is selected). |
| ⌃A, ⌃E, ⌃F, ⌃B, ⌃N, ⌃P, ⌃D, ⌃H | The macOS text keys. |

- **Typing.** Enter on a line holding only indentation empties it. In Python, `else:`, `elif …:`, `except …:` and `finally:` move out to the `if`, `for`, `while` or `try` they belong to when the `:` is typed.
- **The gutter.** Clicking a line number selects the line; dragging extends by lines.

**Not included** (open for review): folding by syntax tree, remembering folds after the pane closes, bracket-pair colours, a minimap, sticky scroll, inline diagnostics and code actions.

## The editor as a component (October 31, 2026)

Macklin asked that the code editor be "a reusable modular (+opt-in) component that is adapted to all code-writing surfaces in the app". In the native app, `CodeEditor` (`native/crates/app/src/code/editor.rs`) is built from three parts a surface chooses:

- **The text** (`CodeDocument`): either a vault file (autosave, disk changes, the file's shared text CRDT, as the Code applet uses) or text in memory (`CodeDocument::memory`): no file and no saving; the surface hears every edit (`DocumentEvent::Changed`), keeps the text where it belongs and replaces it with `set_text`. The name given to a memory document chooses its language by extension.
- **The features** (`EditorFeatures`, `code/features.rs`), each a switch: line numbers, fold arrows and keys, syntax colours, language features (completion, hover, signature help, go to definition, formatting, problems; they also need a server, Settings → Code → Use language servers, ⌥L), the cursor's line, indentation guides, occurrences, scrollbars, find and go to line, word wrap (fixed, or following the setting), **grow** (as tall as its text, with no scrolling inside, for cells and blocks in a page) and read-only (selection and copy only). Keys for a feature that's off do nothing.
- **Presets:** `full` (the Code applet), `plain` (Learn's code questions: line numbers and colours, no language features), `no_language` (a Code tab opened by Learn's Open in Code: the applet's editor without language features, and no language server started for it), `cell` (notebook cells: no line numbers, grows, language features) and `read_only` (code shown, not edited).

Surfaces using it: the Code applet (`full`) and Learn's code questions (`plain`). Notebook cells use it too ([Notebooks](#notebooks-october-31-2026)). Code blocks in notes keep the note editor. Code blocks in chat keep the reply's own layout (selection across a reply, find and streaming depend on it) and take the Code applet's colours instead: fences naming a language the Code applet knows (`py`, `ts`, `c++`, `shell`…) are coloured by its tree-sitter grammars (`code_syntax::highlight_snippet`); others by the note highlighter.

## Notebooks (October 31, 2026)

Macklin asked for Python notebooks supported natively in the Code applet, "instead of me having to start a jupyter notebook server in terminal every single time and opening it in browser", with everything Jupyter supports, Pyright in cells (toggleable like the Code applet's servers), and cells edited in the embedded code editor without line numbers; built in stages. **Stage 1** (this section): open, edit, run and save.

- **Opening.** `.ipynb` files open in the Code applet (links, Files, the home page, where they show as Notebook) as cells. Markdown cells show rendered (the chat's Markdown, maths included) until double-clicked; code cells are the shared editor in the `cell` preset, coloured in the notebook's language.
- **Running.** The kernel starts on the first run, in the notebook's folder, with no Jupyter server: the app finds the installed kernels itself (`native/crates/kernel`: Jupyter's kernel folders, every conda environment's and a `.venv` beside the notebook, and Pythons with ipykernel but no kernelspec) and speaks the Jupyter messaging protocol to them (nteract's BSD-3 `jupyter-protocol` and `jupyter-zmq-client`). Finding the kernels takes about half a second after the notebook opens; a cell run in that time waits (`[*]`, Waiting) and runs when they're found (before October 31, 2026 the run was dropped, leaving only a "Still looking for Jupyter kernels…" notice). Which kernel: the one last chosen for this notebook (remembered in the support folder's `notebook-kernels.json`), else the kernelspec the notebook names, else the first Python. The toolbar picks another; a kernel that fails to start (a broken environment) says why and suggests choosing one. Environments' own kernelspecs, all named `python3`, show under their environment's name (`Python 3.10 (llm)`, renamed `conda-env-<env>-py` past the first).
- **Layout** (redesign, October 31, 2026: Macklin asked for "a bigger redesign of jupyter notebooks UI, as well as making them fit better on smaller width panes; and making better usage of space, nicer controls and overall smooth UX", and chose direction B, Header strip, of [round 1](design/notebook/round1.html)): each code cell is a card with a slim header — ▶ (■ while it runs, which interrupts), the count, then ✓ or ✗ and how long it took this session (milliseconds under a second), a live timer while it runs, Waiting, or Not run — and the cell's tools at the right (move up and down, make Markdown/code, delete, and ⋯ with those, hide or clear outputs), shown for the active cell and on hover. Outputs sit in the card's darker footer, each with copy, hide and clear on hover; text past 24 lines shows them with Show all (and Show less). Hidden outputs are kept in the notebook as JupyterLab keeps them (`metadata.jupyter.outputs_hidden`). Markdown cells show rendered with no frame; editing one gives it a card whose ✓ shows it rendered again. Hovering between two cells shows a line with + Code and + Markdown. The toolbar: Run all ▾ (Run all, Run cells above, Run this cell and below, Restart and run all), Stop and "Running 3 of 7" while cells run, + ▾ (a code or Markdown cell below the active one), the kernel's state dot and name ▾ (every kernel found, Interrupt, Restart, Shut down) and ⋯ (Save, Clear all outputs, Hide/Show all outputs, Terminal in this folder). Panes under 560 px: 8 px margins instead of 20, icons without words, the kernel's environment name alone, and the cells' tools folded into ⋯.
- **Keys:** command mode and edit mode in both keymaps. See [Notebook keys](#notebook-keys-november-3-2026).
- **Scrolled outputs:** long outputs scroll in a bounded area that follows their end. See [Notebook keys → Outputs that follow their end](#outputs-that-follow-their-end).
- **Outputs** (Stage 1): printed text (stderr tinted), with ANSI colours and progress bars that redraw a line (`\r`); errors with their coloured traceback; values; PNG and JPEG pictures (at the size the kernel gives, else their pixels, never wider than the column); Markdown and LaTeX outputs through the Markdown renderer; `input()` answered in a field under the cell; `clear_output` and updated displays. Longer than 2,000 lines, text shows the first 2,000 with Show all.
- **Rich outputs** (Stage 2): HTML (pandas tables, `display(HTML(…))`, libraries' `_repr_html_`) and SVG are drawn by the app's HTML engine (Blitz, as the EPUB reader uses: `epub_engine::snippet`, no scripts, nothing loaded but `data:` URLs), off the UI thread, in the theme's colours, as tall as they are (cut at 6,000 px). HTML comes first, as JupyterLab chooses, unless it needs scripts (Plotly's and Bokeh's), when the output's other forms show. Tables wider than the column are cut, not scrolled.
- **Widgets** (Stage 2): ipywidgets are drawn with the app's own controls, not JupyterLab's JavaScript: the widget protocol (ipywidgets 8) runs over the kernel's comms (`kernel::KernelEvent::CommOpen`/`CommMsg`, `Kernel::comm_msg`). Sliders (integer, float, log, selection, range), text and number fields, text areas, checkboxes, toggle buttons, dropdowns, selects, radio buttons, toggle buttons, multiple selection, buttons, labels, HTML, progress bars (`tqdm.notebook`), images, boxes, tabs, accordions, stacks and Output widgets (`interact`, `with out:`: outputs of the request in its `msg_id` go to it). A control changed here updates Python as it moves (or on release, with `continuous_update=False`); Python changing a widget changes it here. Widgets from packages with their own JavaScript (ipympl, Plotly's FigureWidget, ipyleaflet) say so. Widget state isn't saved in the notebook: reopened, their outputs show their text.
- **Outputs that run JavaScript** (Stage 2; Macklin chose live, inside the cell): Plotly (`application/vnd.plotly.v1+json`, through plotly.js), Altair and Vega (Vega-Lite 3–5 and Vega 5, through vega-embed), `application/javascript` (with Jupyter's `element`) and HTML with scripts (Bokeh, Plotly's HTML renderers, folium…) are live pages in the cell, as tall as their content. Each is a page of the app's browser engine drawn by GPUI (`crate::web_view`): the engine renders it off screen, every frame is copied into a picture (`osr::FrameSink::capture`), so it scrolls, clips and stacks with the notebook (a native page surface, like the browser pane's, can't be clipped by the cell list); the pointer over it goes to the page (moves, clicks, drags, sideways and ⌘-scrolls; up-and-down scrolling scrolls the notebook). The libraries load from their CDNs (cdn.plot.ly, jsdelivr, cdnjs), so these outputs need the internet; each page also gets the notebook's earlier JavaScript outputs, for libraries that load themselves in one output and draw in a later one (Bokeh's `output_notebook`, Plotly's `init_notebook_mode`); RequireJS is there for HTML and JavaScript outputs only (with it, plotly.js and Vega register as modules, not globals). A page closes when its output goes.
- **Python help across cells** (Stage 3): Pyright sees the notebook's code cells joined into one Python file in order (`code/notebook_lsp.rs`; only the server sees it, beside the notebook as `<name>.ipynb.py`), so a name defined in a cell is known in the cells after it: completion, hover, signature help, problems (split back to their cells) and go to definition (inside the notebook it moves to the cell). Each code cell's document has a language bridge (`CodeDocument::set_bridge`, `LanguageBridge`): requests carry the cell's text, so the joined file is never behind the keystroke that asked. The joined file starts with `from IPython.display import display`; IPython's own lines (`%magic`, `!shell`) are blanked to spaces of the same length. Problems about notebook habits are left out: a cell's last value shown ("Expression value is unused"), `await` at the top level, `get_ipython`. Pyright resolves imports in the kernel's Python (`LanguageServers::set_python`: code_lsp answers Pyright's `workspace/configuration` `python.pythonPath` for the notebook's folder). It follows Settings → Code → Use language servers (⌥L), as code files do. A notebook opened while they're off starts its server when they're turned on (before October 31, 2026 it stayed without one until reopened).
- **Scrolling to a cell:** a cell that becomes active (added, ⇧↵ to the next, a definition shown) is scrolled into view.
- **A cell the kernel didn't run** (an earlier cell failed, or the kernel stopped or restarted first) says so under it.
- **Not yet:** keys typed into a JavaScript output (a text box in a Bokeh app); widgets from packages with their own JavaScript (ipympl, Plotly's FigureWidget, ipyleaflet), which need JupyterLab's widget manager in the page talking to the kernel's comms.
- **Saving.** The notebook is written as Jupyter writes it (`native/crates/notebook`: keys sorted, one-space indent, sources and text outputs in lines; a notebook Jupyter wrote reads and writes back byte for byte, checked on 81 notebooks on Macklin's Mac: 71 identical, the other 10 written by Colab or VS Code in their own layout, which a save turns into Jupyter's), outputs included. Saving is manual, as for code files (Macklin, October 31, 2026: "jupyter notebooks shouldn't auto-save, same as the code applet"): ⌘S in a cell or the notebook writes it; the toolbar's Saved/Unsaved and the tab's dot show what isn't written yet (edits, runs' outputs); closing the tab or quitting asks, and Don't Save puts the notebook back as its file has it. A change on disk merges by cell (`notebook::NotebookFormat`).
- **Undo** (October 31, 2026; Macklin: deleting, moving and other actions on a cell "should enter the undo buffer, so undoing after those actions undoes them properly"): ⌘Z and ⇧⌘Z walk one timeline for the whole notebook, in order: each typing step in any cell (the cell's editor keeps its own text history; the notebook records which cell each new step was in) and each change to the cells (added, deleted, moved up or down, made code or Markdown). Deleting the last cell and the empty cell put in its place undo together. Undoing shows and focuses the cell it changed; a deleted cell comes back with its editor, so its own typing history comes back too. Running cells and outputs (clearing, hiding) aren't on the timeline. A change on disk merged in starts the timeline again (each cell's text history stays).
- **The kernel ends** when the notebook's tab closes.

Engineering defaults Macklin has not chosen, open for review: the kernel starts at the first run, not when the notebook opens; each Code tab on a notebook has its own kernel; a notebook's `kernelspec` is kept as the file says (this Mac's names, such as `llm-py`, aren't written into it), only added when it has none; the same field changed on both sides of a disk change keeps one side (a cell's source edited in two places at once isn't merged within the cell); `input(…, password)` isn't hidden while typed.



## Notebook keys (November 3, 2026)

Macklin, November 3, 2026: "can you make sure we have good key control+navigation inside jupyter notebooks, and also are able to delete cells make a new cell below/above, moving a cell etc; hiding outputs, and so on -- also ... make it so by default jupyter notebooks having scrolling outputs that autoscroll to bottom of the output (but stop if you start scrolling up, like t3code)". An earlier note of his asked that "in jupyter notebooks + vim mode, there needs to be good navigation ability: going into and out of code blocks, running cells, deleting cells, navigating next/prev cell".

### Sources

The keys follow the agreed shortcuts of these upstream defaults:
- JupyterLab 4: `packages/notebook-extension/schema/tracker.json` and `packages/mainmenu-extension/schema/plugin.json` (`I I`, `0 0`), at revision `aaf68f40960fece20b7563a162a12b9edbb1412b` ([tracker.json](https://github.com/jupyterlab/jupyterlab/blob/aaf68f40960fece20b7563a162a12b9edbb1412b/packages/notebook-extension/schema/tracker.json), [plugin.json](https://github.com/jupyterlab/jupyterlab/blob/aaf68f40960fece20b7563a162a12b9edbb1412b/packages/mainmenu-extension/schema/plugin.json)). Merging and splitting copy `packages/notebook/src/actions.tsx` (`mergeCells` joins with a blank line into the first cell; `splitCell` trims the blank lines at the cut and keeps the original cell as the last part). Scrolled outputs: `packages/cells/style/widget.css` (`.jp-mod-outputsScrolled`, `max-height: 24em`) and the cell's `scrolled` metadata (`packages/cells/src/widget.ts`).
- The classic Notebook's keyboard manager, for the keys JupyterLab 4 dropped (`O` toggle output, `⇧O` output scrolling, `⇧V` paste above): `nbclassic/static/notebook/js/keyboardmanager.js` at `173fdfecbda8e4e6a70d865fda7970ceb5239137` ([source](https://github.com/jupyter/nbclassic/blob/173fdfecbda8e4e6a70d865fda7970ceb5239137/nbclassic/static/notebook/js/keyboardmanager.js)).
- VS Code: `src/vs/workbench/contrib/notebook/browser/controller/{editActions,executeActions,insertCellActions}.ts`, `contrib/cellCommands/cellCommands.ts`, `contrib/navigation/arrow.ts` and `contrib/clipboard/notebookClipboard.ts` at `2b773f4b24ed9cf74c4afbfbdb6f66200ff5683d` ([cellCommands.ts](https://github.com/microsoft/vscode/blob/2b773f4b24ed9cf74c4afbfbdb6f66200ff5683d/src/vs/workbench/contrib/notebook/browser/contrib/cellCommands/cellCommands.ts)): ⌥↑ ⌥↓ move a cell in command mode, ⌃↵ runs, ⇧↵ runs and selects below, ⌥↵ runs and inserts below, Enter edits, Escape leaves, ⌘⌫ deletes, ⌥⌫ clears outputs, ⌘C ⌘X ⌘V ⇧⌘V copy, cut and paste.
- Zed's and VS Code's Vim notebooks: `j` and `k` past a cell's first or last line continue into the next cell.

### Two modes

- **Edit mode** is a cell's editor (in Vim mode, the cell's own Vim modes). **Command mode** is the notebook itself holding the keys, with the active cell marked by an accent edge and border (the design tokens' `accent`, no glow); other selected cells get the same mark, fainter.
- **Regular mode**, as JupyterLab and VS Code: Escape in a cell enters command mode. The cell's popups, find bar and extra cursors take Escape first; the cell passes it on when it has nothing to undo. Enter edits the cell. A Markdown cell being edited shows rendered again on Escape.
- **Vim mode**: Escape in a cell's insert mode goes to its normal mode. Escape in normal mode with nothing pending goes to command mode (the app's "second Escape focuses the pane"). In command mode, Enter edits the cell in its normal mode and `i` in insert mode. `a` is Jupyter's insert above here, not an edit key.
- The footer shows the mode: `COMMAND`, `EDIT`, or in Vim mode the cell's own badge (`NORMAL`, `INSERT`, `VISUAL`) and its pending keys. It also shows the active cell (`Cell 3 of 7`), how many cells are selected, and a hint. The footer is its own view, so a cell's cursor moving redraws only it.
- Focusing the pane again returns to the mode it was in. Clicking a cell's header or outputs from command mode, or from another cell's editor, selects that cell in command mode.

### Keys

Command mode, both keymaps unless marked. In regular mode gpui binds the single letters; in Vim mode the app's Vim layer binds them, in the context `Notebook && !CodeEditor && !Input`, which beats the workspace's `x`.

| Keys | Does |
|---|---|
| Enter; Vim `i` | Edit the cell (`i`: in insert mode) |
| Escape | Command mode; collapses a selection |
| `j` `k`, ↓ ↑ | Next, previous cell (Vim takes a count: `3j`) |
| `gg` `G`, ⌘↑ ⌘↓, Home End | First, last cell (Vim: `5G` is cell 5) |
| ⇧J ⇧K, ⇧↓ ⇧↑ | Extend the selection down, up |
| ⌘A | Select all cells |
| `a` `b` | Insert a code cell above, below; stays in command mode on it |
| `d d`, ⌘⌫ | Delete the selected cells |
| `z`, ⇧Z (Vim also `u`, ⌃R) | Undo, redo: the notebook's timeline (cell changes and typing in order), the same as ⌘Z |
| `x` `c` `v` ⇧V, ⌘X ⌘C ⌘V ⇧⌘V | Cut, copy, paste below, paste above (cells; one clipboard for every notebook) |
| ⌥↑ ⌥↓, ⌃⇧↑ ⌃⇧↓; Vim also `[e` `]e` | Move the selected cells up, down |
| `y` `m` `r` | Make code, Markdown, raw |
| ⇧M; ⌃⌫; ⌃⇧M | Merge the selection (one cell: with the one below); merge with the cell above; merge with the cell below |
| ⌘↵ ⌃↵, ⇧↵, ⌥↵ | Run; run and select the next (a new cell after the last); run and insert below (also in a cell) |
| `o`, ⇧O | Hide or show the outputs; scroll long outputs or show them in full |
| ⌥⌫ | Clear the selected cells' outputs |
| `i i` (regular), ⌃C (Vim), ⌘. | Interrupt the kernel (⌘. in a cell too) |
| `0 0` | Restart the kernel |

In a cell: ⌘↵ ⌃↵, ⇧↵ and ⌥↵ run, and ⌃⇧− splits the cell at the cursor: the text before the cursor becomes a new cell above, and this cell keeps the rest, its id and its outputs. In a cell's Vim normal mode, `j` on the last line and `k` on the first move into the next or previous cell, on its first or last line, at the same column. A rendered Markdown cell is selected in command mode instead.

`Space e` is the notebook's own menu in Vim mode, from command mode and from a cell's normal mode:

| `Space e …` | Does |
|---|---|
| `r` `a` | Run the cell; run all |
| `k` `j` | Run the cells above; run this cell and below |
| ⇧R ⇧A | Restart; restart and run all |
| `i` | Interrupt |
| `c` ⇧C | Clear the cells' outputs; clear all outputs |
| `o` | Hide or show all outputs |
| `h` | Hide or show the input |
| `s` | Split the cell at the cursor |
| `n` | Choose the kernel (a picker over the window's foot) |

⌃H ⌃J ⌃K ⌃L stay pane keys everywhere, and Space is the leader in command mode. Every key is a registry action in group Notebooks (`keymap/defaults.rs`), so the Commands palette, which-key, `?`, ⌘? and Settings → Hotkeys list them. The cell's ⋯ menu also shows each item's key.

**Decisions where the sources differ:**
- Moving a cell: VS Code's ⌥↑ ⌥↓, and JupyterLab 4's ⌃⇧↑ ⌃⇧↓ as well. ⇧J ⇧K stay Jupyter's extend-selection, so Vim mode moves cells with `[e` `]e`, as Code's Move lines does.
- Interrupt: `i i` (Jupyter) in regular mode only. In Vim mode `i` edits the cell, so ⌃C (as the chat's Stop) and `Space e i` interrupt. ⌘. works in both modes.
- `0 0` restarts without asking: JupyterLab asks first, the toolbar's Restart doesn't.
- `z` undoes the notebook's newest change, typing included, as JupyterLab 4's `undo-cell-action` does on its shared model. The classic Notebook's `z` restored only the last deleted cell.
- `a`, `b`, `m`, `y`, `r`, pasting and merging in command mode stay in command mode (JupyterLab). VS Code's insert actions focus the new cell's editor. The same commands from a cell (the palette, the ⋯ menu) put the keys in the active cell's editor.
- Changing a cell to Markdown in command mode shows it rendered, if it has text.
- Selection: a contiguous range, from an anchor to the active cell (JupyterLab's marked cells). Commands that take several cells act on the whole range: delete, cut, copy, move, change type, merge, run, hide output, output scrolling, hide input and clear outputs.
- Hidden input is JupyterLab's `metadata.jupyter.source_hidden`. The cell shows "N lines hidden · Show", and Enter shows it again.

### Outputs that follow their end

By default a code cell's outputs sit in a bounded area 24 lines (432 px) tall, as JupyterLab's scrolled outputs do (24em). The area scrolls with the theme's thin scrollbar.
- **Following.** While output grows, the area stays at its end. Scrolling up stops it following. Scrolling back to the end follows again, and so does the area's **Latest** button, which shows while it isn't following. This is T3 Code's chat behaviour, which the app's chat has through gpui's `FollowMode::Tail`. A div's scroll area has no follow mode, so `notebook_ops::Follow` keeps the same rule.
- **Click in to scroll it** (Macklin, November 16, 2026: "when scrolling your scroll doesn't become trapped by output cells, you first have to click in to be able to scroll them, then clicking out resets it"). Until it's clicked into, a wheel over the area scrolls the notebook and the area stays put, so scrolling through a notebook never gets caught in an output. A click into it (its text, its scrollbar, anywhere in it) lets it take the wheel, even at its edge (the innermost scroll area takes the wheel, docs/design-system.md → Scrolling); a click anywhere outside it gives the wheel back to the notebook. One area at a time takes it. Its scrollbar can be dragged either way, and following and Latest work as before. The area lets the wheel through with gpui-fast's twenty-seventh patch (`scroll_wheel_passthrough`, native/vendor/README.md).
- **Cost.** It is per cell and does no per-frame work: the end is set (`ScrollHandle::scroll_to_bottom`) only when the outputs' signature changed since the last time (their count, their text's length and the width). The wheel listener redraws only when following changes. Nothing reads the pointer while drawing.
- **Long text.** A scrolled area keeps a text output's last 2,000 lines, where it is growing, with Show all. Unscrolled outputs keep their first 24 lines with Show all, as before.
- **The setting** is the cell's `scrolled` metadata, as Jupyter keeps it: absent or `"auto"` scrolls, `false` shows outputs in full. ⇧O and the ⋯ menu write `true` or `false`.

### Where it lives

- `code/notebook_keys.rs`: the actions, their handlers on the notebook's root, the selection, the cell clipboard, and the footer (`NotebookStatus`).
- `code/notebook_ops.rs`: the pure parts, with their unit tests: the selection range, moving a block as neighbour swaps, merge, split, paste, the cell flags, a scrolled text's tail, the edge rule for `j` `k`, and `Follow`.
- `code/vim.rs`: the cell's `j` `k` edge (`EditorEvent::LeaveCell`) and `vim_insert`.
- Each command is one group on the notebook's undo timeline. Merge and kind changes reuse the replace step (`CellStep::Kind`); moves reuse `CellStep::Swap`.

### Verification

- `cargo test -p notolibra-native --bin notolibra-native notebook::ops keymap vim_layer`:
  - `notebook::ops` (12 tests: selection, block moves and their undo, merge, split, paste, kinds, scrolled metadata, Jupyter flags, tails, the `j` `k` edge, following and pinning);
  - `keymap::tests::a_notebooks_regular_keys_follow_jupyterlab_and_vs_code` (the letters in command mode only, never in a cell);
  - `vim_layer::tests::a_notebooks_command_mode_has_jupyters_keys_and_its_cells_keep_their_own` (each key runs at once with nothing ambiguous; `x` beats close-tab; a cell's normal mode gets the `Space e` menu and none of the letters).
- `NOTOLIBRA_CODE_TEST=notebook-keys` (`code/check_notebook_keys.rs`) drives real key events in the hidden window with the Code check's scratch vault:
  - regular mode: Escape from a cell into command mode; `j` `k` ↓; `a`; `d d`; `b` then `z`; `d d` then `z`; ⌥↑ ⌥↓; `m` `y`; Enter and Escape; ⇧J and Escape; `o` twice; ⇧↵;
  - Vim mode: `i` then Escape (normal) and Escape again (command mode); `j` `k`; `x` (the tab stays) and `u`; `d d` and `z`; `]e` `[e`; `m` `y`; `i` editing in insert; `j` and `k` crossing cells from normal mode, a cell entered for the first time in normal mode; `k` into the rendered Markdown cell; a 24-cell notebook with outputs opened in Vim mode, every cell with a normal-mode engine, clicked into, then walked down with `j` three keys at a time through cells never shown, each in normal mode and nothing typed;
  - on a real kernel, a cell printing 400 lines over 12 s: the area stays at its end; before a click into it, a wheel over it scrolls the notebook and leaves the area at its end; a click into it lets it take the wheel; a wheel up then scrolls only the area and stops it following while lines arrive; a wheel down to the end follows again; a click outside gives the wheel back to the notebook.

  November 3, 2026: 26 pass. November 16, 2026, with the click-in steps: 33 pass. Pictures: `native-code-window-notebook-command-mode.png`, `native-code-notebook-output-scrolled-up.png`.

  ```sh
  cargo build -p notolibra-native
  NOTOLIBRA_BACKGROUND=1 NOTOLIBRA_URL=about:blank NOTOLIBRA_CAPTURE=/tmp/nbk-shots/native.png NOTOLIBRA_CODE_TEST=notebook-keys \
    NOTOLIBRA_SUPPORT_DIR=/tmp/nbk-support target/debug/notolibra-native
  ```
- The unit tests alone cover: merge, split, paste above and below, ⌘A, the `Space e` menu, ⇧O, hidden input, clear outputs, and the scroll chaining at an area's edge.

## Code in chat

Requested October 14, 2026, when `@` in chat didn't list the open code file.

- **Attaching a whole file.** Type `@` in a chat's composer: code files are listed with notes and documents, open ones first and marked Open. The chip (`code two_sum.py live`) is live, like a note's. The file's text is captured from the code host when the message is sent, so edits the applet hasn't saved yet are included and marked as such. Text over 40,000 characters is truncated.
- **Quoting lines.** ⌘L in a Code tab quotes the selected lines (`code two_sum.py lines 3–7`). With nothing selected, it attaches the whole file.
- **The editor's right-click menu** (November 16, 2026; Macklin: "when right clicking with selected text in the code editor (regular or jupyter) we can add to chat with a reference to that exact line number/the file/the exact selection"). A Code tab and every notebook cell have a menu: "Add selection to chat" ("Add file to chat" with nothing selected; "… to tutor" in tutor mode), with ⌘L shown beside it, then Cut, Copy and Paste. It does what ⌘L does. The chip carries the file's path, the lines and the exact selected text. A notebook's chip also names its cell (`code fit.ipynb cell 2, line 2`), and its lines are counted within that cell. The agent gets `notebook cell: 2` above the range. A right-click focuses the editor it lands on, as VS Code does, so a cell that wasn't the active one becomes it and its selection is the one quoted. `EditorFeatures::chat_menu` turns the menu on: on in Code tabs and cells, off in Learn's code questions and read-only code.
- **Where they go.**
  - The agent receives each chip as a `<context kind="code">` or `<context kind="code-selection">` entry with the path, the language and the line range.
  - Clicking a selection's chip opens the file at its first line.
  - Conversation notes quote selections as fenced code in the file's language.
- **Links in replies.** Links in the agent's replies to vault code files (`[[Code/two_sum.py]]`, or a cited `two_sum.py:12` or `#L12`) open in the Code applet at that line.

## Language servers

**Choosing a server** (October 31, 2026; Macklin: "lets use ty, and in options have a way to swap between language servers (for notebooks, and for general python files; we should also be able to configure this for other languages in future-proofed kind of way)"). Every server is listed for the languages it serves (`code_lsp::servers::default_servers`, in order of preference), and which one a document uses is chosen per language and per surface (`code_lsp::Surface`: files, notebooks; more can be added) by the `codeServers` setting (`code_lsp::ServerChoices`: `python=ty, python.notebook=pyright`). A language or surface not named is Automatic: the first server listed for it that's installed (else the first, which then says it's missing and how to install it); notebooks not named follow their language's files. Settings → Code → Language servers shows a choice for each surface of every language more than one server serves (today Python), so a new server for a language brings its own choice with no other change. Changing a choice moves every open document to its new server, its text and version kept (`LanguageServers::set_choices`). Python: **ty** first (Astral's Rust type checker and language server, MIT; `ty` on the PATH, else `uvx ty server`), then Pyright. ty doesn't guess the return types of functions without annotations, so untyped libraries' results (scikit-learn's) aren't flagged; it checks against a notebook's kernel environment through `VIRTUAL_ENV` or `CONDA_PREFIX` (restarted when the kernel changes). Pyright, when chosen for a notebook, runs with its type checking off as Pylance does (a `# pyright:` line at the top of the joined file).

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

The applet is Tessera (Macklin's minimal IDE, a separate project; its `docs/architecture.md` explains each decision) fitted into Second Brain. Tessera had no commits when it was ported, so the source used is identified by content: SHA-256 of its `src`, `extensions` and styles listing is `3b045360c37a396567a02ba91b0158d0af4ec7cecd39bdb72e72d3c07161f3b5` (October 14, 2026).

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

- Code files autosave, like notes. ⌘S saves at once. (Native app: superseded October 31, 2026 by manual saving; see [product design](product-design.md).)
- The Code folder defaults to `Code` at the vault root.
- New files start from a minimal template per language. Python starts empty.
- HTML files keep opening in the browser.
- **Not included:**
  - running code;
  - a debugger;
  - rename-symbol across files, find references and code actions;
  - search over code files;
  - soft wrap and folding (the native editor has both: [Native editor](#native-editor-october-30-2026));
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

## Vim mode and history (November 3, 2026)

`=` indents lines by the language's brackets (`code_model::indent::reindent_rows`), and back and forward (⌃− ⌃⇧−, and Vim's ⌃O ⌃I past the engine's jump list) go through the places the cursor jumped from, ten lines or more (`code/history.rs`); `:e`, `:r`, the shell and filters, `q:`, global marks and the completion menu work as in notes. See [keymaps.md → The third pass](keymaps.md#the-third-pass).

## A flood of output (November 3, 2026)

Macklin ran `for i in range(10000000): print('lots of lines')`; the app lagged and hung when he deleted the cell. Each stream message joined and rescanned the cell's whole output (quadratic), and nothing bounded it. Now (`notebook::append_output`): new text is appended in place, and only the last line is read again for `\r` and backspaces; a stream output keeps its first 1,000 lines (256 KB) and its last 4,000 (768 KB), with one line between them counting the rest (`[… 9,995,000 lines not kept …]`, a text line, so the `.ipynb` stays valid nbformat), as Macklin asked ("keep the first so many lines as well not just last"). Notebooks saved with a flood open trimmed too. Checks: `cargo test -p notebook` (the flood keeps its start, end and count; 20,000 large chunks append quickly) and `NOTOLIBRA_CODE_TEST=notebook-keys` step "a flood of output…" (300,000 lines from a real kernel; the app keeps drawing; the cell deletes in under a second).

