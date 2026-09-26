# AI Second Brain

Preview **0.2.136** adds **Recent notes** and **References** ribbon screens. Browse edited/created notes and popular/recent references in searchable 25-row pages. Links and tags resolve to the same note and share counts; missing tag pages remain browseable. New reference activity is tracked locally; older history uses last-edit fallback dates, with **Date unknown** only when no usable date is available. Validation: `npm run test:activity`, `npx vitest run tests/activity.test.ts tests/activity-worker.test.ts tests/knowledge.test.ts`.

A Markdown knowledge workspace shared by a human and AI. The initial experience combines an Obsidian/Logseq-style editor, a T3 Code-style AI interface, and flexible dockable panes.

**Status:** version 0.2.186 brings drawings to tldraw's core feature set: 19 shapes with labels, sticky notes, highlighter, frames, images, multi-point lines, arrows that bind to shapes and curve, rotation, groups, locking, alignment, snapping and grid, pages, a context menu, links from shapes to notes or URLs, PNG/SVG export and a shortcuts dialog (`?`). Type `/drawing` in a note to create and embed a drawing, or embed one frame with `![[Drawing#Frame name]]`. Version 0.2.185 adds **Drawings**: New tab → **Drawing** opens a tldraw-style canvas (pen with pressure, shapes, arrows, text, eraser, styles, undo) saved as an ordinary Markdown note in your inbox. Embed one with `![[Drawing name]]` to show a preview in any note; click it to open the canvas. Previews are cached images rendered off the main thread, so a note with a hundred drawings still scrolls at full frame rate (see [drawings](docs/drawings.md); validate with `npm run test:drawings`). Version 0.2.184 adds an AI **Chat** pane using the Codex CLI on this computer: streamed replies with a work log, approvals and history; `@` to attach notes, PDFs and books; ⌘L to quote a selection from a note, PDF or book; and reader tools that let Codex read any PDF page or book chapter and see what you have open (see [AI chat](docs/ai-chat.md); validate with `npm run test:chat`, which uses a fake Codex). Version 0.2.140 shows reference dates without the Estimated prefix. Version 0.2.139 keeps the active tab fully visible after closing tabs, including narrow panes (validate with `npm run test:tab-strip-close`). Version 0.2.138 sorts older references using clearly labeled estimates from the referring note’s last edit, puts unknown dates last, and records references discovered after reopening. Version 0.2.137 adds Open tabs in the ⌘K search palette, with direct ⌘⇧K access across all panes (validate with `npm run test:open-tabs`). Version 0.2.136 adds the activity browsers described above. Version 0.2.135 favors matching open notes and then recently created notes in wiki/page-tag suggestions (validate with `npm run test:completion-ranking`). Version 0.2.134 preserves the editor session and scroll position when renaming a note (validate with `npm run test:rename-scroll`). Version 0.2.133 fixes inherited bullet spacing so a new bullet indents on the first Tab and deletes in one press (validate with `npm run test:bullet-continuation`). Version 0.2.132 lets consecutive hyphens form Markdown dividers without inserting bullet spacing (validate with `npm run test:typed-divider`). Version 0.2.131 preserves bullet Markdown when pasting after an empty marker (validate with `npm run test:bullet-paste`). Version 0.2.130 selects the most recently viewed surviving tab when closing the active tab, falling back to the tab on its left (validate with `npm run test:tab-close-recency`). Version 0.2.129 restores the visible note position after opening a PDF embed and navigating back (validate with `npm run test:pdf-back-scroll`). Version 0.2.128 fixes selection gaps on wrapped embed source text after scrolling (validate with `npm run test:embed-selection`). Version 0.2.127 gives long embedded-source titles proper ellipsis overflow (validate with `npm run test:embed-title`). Version 0.2.126 keeps reference counts stable when returning from block editing to preview. Version 0.2.125 fixes clipped block-reference popovers. Version 0.2.124 makes block sources directly editable with the normal live-preview editor and autosave. Version 0.2.123 added unfilled dotted PDF region outlines and softer text highlights. Version 0.2.122 introduced durable block references, editable source embeds, slash commands and a persistent worker-owned knowledge index. See [block workflows and architecture](docs/block-system.md).

Type `/` for commands or `((` to choose a block. Validate the block workflow with `npm run test:blocks`; the test uses a temporary vault and hidden window. Validate reference popup text and clipping with `npm run test:block-reference-popover`.

Design first for Macklin's daily use. Desktop comes first in Electron, using T3 Code's CLI/server integration and Effect approach. Android and personal sync follow as high priorities. The application is proprietary for now, and hosted end-to-end encrypted sync is the paid offering. The local app remains usable without a subscription.

## Start here

PDF annotation browsing: click a note-linked highlight to see its source notes. The PDF sidebar supports page/source grouping, search, type/current-page filters, passage jumps, and opening the exact note reference. Drag its divider to resize; widths persist per pane. Validate with `npm run test:pdf-annotations`.

- [Product design specification](docs/product-design.md) — confirmed behavior, scope, acceptance scenarios, architecture references, and unresolved engineering questions. This is the repository's working product specification.
- [Reference documents](docs/references/README.md) — copied vault-convention examples, the historical brainstorm, source provenance, and the supplied interface reference.
- [Agent instructions](AGENTS.md) — entry points and scope for work in this directory.
- [HTML mockups](mockups/index.html) — static screens for the defining workflow. Their dark workspace direction is used for version 0.1.
- [Version 0.1 scope and architecture](docs/version-0.1.md) — what works, preview limitations, upstream provenance, and the next approval boundary.

## Try the app

On macOS, open `release/mac-arm64/Second Brain.app` after packaging (Intel builds use `release/mac/`). Start with **Try the sample vault**, or **Open vault** to select an existing Markdown folder. Use **New note** and **Write / Read**. Edits save automatically after a short typing pause; ⌘S saves immediately. Search uses ⌘K; create a note with ⌘N. New notes default to timestamped Zettels using your configured Unique Note template and folder. Use ⌘/Ctrl+Shift+N for named notes, template selection, and dated reviews; ⌘/Ctrl+Shift+D opens today. Configure destinations, formats, and Templater compatibility in Settings → Notes & templates. Existing Obsidian settings provide defaults until overridden.

**Write** now uses Logseq-style note typography and spacing: bundled 16px Inter, 24px line height, denser list spacing, a 700px note column, and headings without underlines. Click formatted text to edit; inline syntax appears only around links or formatted spans touched by the caret or selection while bullets, numbers, and checkboxes stay rendered. Use the code icon beside Write for raw Markdown. Click checkboxes to toggle tasks; click links to open them (Alt-click edits their source).

The Files sidebar now uses Pierre Trees, matching Code Librarian’s library-based approach. It shows compact rows and hierarchy guides. Markdown notes omit their file icons and `.md` endings; other file types retain icons and extensions. Use its top tabs for files, search, bookmarks, and recent notes. Right-click a folder for actions. The small toolbar creates notes/folders, changes sorting, reveals the current note, and collapses folders. Drag the sidebar edge to resize it. The vault menu is at the bottom. Expansion, sorting, bookmarks, and width survive restart.

Press **Cmd/Ctrl+K** for quick search: page names and aliases appear first, followed by matching text blocks. Expand **Refine** beside the result count to choose **All**, **Pages**, or **Blocks**, and toggle **Match case**, **Whole words**, or **Exact phrase** to narrow results. Whole-word and phrase modes disable fuzzy page matching. Each search view remembers its own filters. Arrow keys select; Enter opens the page or jumps to the matching text. Modified clicks keep/background-open tabs. The sidebar Search tab stays docked with its own query and optional folder scope. Searching never creates a file; use the explicit Create page action to add one to the inbox. [Search behavior and measured performance](docs/search.md).

Use the header arrows or ⌘[ / ⌘] (Ctrl on other platforms) to navigate back and forward within each pane group. Clicking a centered folder breadcrumb opens Files, expands its ancestors, and highlights the folder. The filename breadcrumb reveals the note itself. Navigation history lasts for the current workspace session.

Folding changes only the current note view, never the Markdown. Nested folds are retained when reopening their parent, and folds survive Read/Write/source switching during the current view session. Navigating to a hidden heading or mention reopens its containing sections. Folding is independent between panes and resets when the note view is replaced or the app restarts.

The right **Outline** pane follows the last-used note, updates while you type, and highlights the section near the top of the viewport, or its nearest visible parent when that section is collapsed. Click a heading to jump there. Search keeps matching headings and their ancestors; chevrons fold sections and the dotted depth bar limits expanded levels (the first stop expands all). Hover a stop to see its heading count. Arrow keys navigate the tree; Enter jumps and focuses the editor, while Space jumps without leaving the outline. The top-right sidebar button hides/reopens it. Drag its tab to any pane or split, and resize it like other views. Folding and layout survive restart.

At the bottom of each note, **Linked mentions** contains explicit links and page tags, including links in Properties such as Related. Expand **Unlinked mentions** to find plain-text occurrences of the note’s filename or aliases in other notes. Names match without case sensitivity, with whole-name boundaries; text already inside links, tags, code, comments, or frontmatter is excluded. Counts are referring blocks, deduplicated within each section. Both sections support filtering, collapse/expand-all, and jumping to the source. A block containing both a link and a separate plain occurrence can appear in both sections.

The note header is compact and uses icon controls with tooltips for source, writing, reading, and saving. The custom Note details panel is removed; the document uses the available workspace width.

Click the large filename above Properties to rename it. Enter or clicking away confirms; Escape cancels. The `.md` extension stays implicit. Renaming updates supported note-body wiki/Markdown links, tabs, history, bookmarks, and recent files while preserving and automatically saving pending edits. Duplicate names and external conflicts show an error.

Frontmatter now appears as **Properties** above the note: edit fields, dates, tags, aliases, numbers, and checkboxes, or add a property. Changes save automatically through the same queue as note text. The source icon shows the original YAML; unusual or invalid YAML remains available there without losing information.

Inline `#tags` use a compact purple tint, including nested and Unicode tags. Click to open the referenced note, or Alt-click to edit in live preview; code, escaped hashes, headings, and link fragments stay literal.

Type `[[` to choose a vault file. Matches show filenames and folder paths; use ↑/↓ or Page Up/Down to select, Enter/Tab to insert, and Escape to dismiss. The list is virtualized and includes notes and attachments. Duplicate filenames insert an explicit vault path. Completion works in live preview, raw source, and table cells, and preserves existing aliases and closing brackets.

Images preview inline in Write and Read: `![[photo.png]]`, `![[photo.png|400]]`, or `![Caption](Assets/photo.png)`. Local audio and video embeds show playback controls. Click an image or use **Edit embed** to edit its source. Missing files show a helpful message; PDF and note embeds are not supported yet.

Tables render in both Write and Read. Click a cell to edit its Markdown, use Tab/Shift-Tab to move between cells, or Enter to move down. **Add row** and **Add column** extend the table; the table’s code icon exposes its raw source. Tables wrap to fit the note; grids with too many columns scroll within the note.

Right-click a bullet and choose **Collapse till this level** to keep that depth visible throughout the note (or focused branch). **Collapse children** folds only that bullet’s subtree; **Expand children** reopens all levels in it.

Lists keep their shape while you write: Enter at the end of a parent’s text creates a sibling after its complete subtree, Shift-Enter adds a line within it, and Tab/Shift-Tab moves an item together with its children. Enter on an empty nested item moves it after its parent’s branch at the parent’s level, preserving the remaining children; Enter on an empty top-level item exits the list. Home starts at the text; Backspace there outdents or removes the marker. Raw Markdown remains available through the source icon. [Logseq reference measurements](docs/logseq-editor-reference.md).

Callouts such as `> [!info] Feedback` render with Obsidian-style colors and icons in Write and Read. Use `[!tip]+` for an initially expanded foldable callout or `[!warning]-` for a collapsed one. Nested callouts and Markdown content are supported. Hover for **Edit callout**, or double-click its body to edit the original Markdown. Callouts inside lists currently retain source in Write; Read renders them.

Open **Settings** with the button beside the vault name or **⌘/Ctrl+,**. Search across General, Editor, Appearance, Files & links, and the Hotkeys reference. Adjust note font, size, spacing and width; editor spellcheck, formatting pairing and source line numbers; indentation guides; preview tabs; and Markdown file labels/icons. Default note view applies to newly opened tabs. Controls save automatically; an inbox path is committed with **Save folder**. Preferences live in `.second-brain/settings.md`, preserving other properties and prose. Current scope is vault-wide preferences; shortcut remapping and scoped overrides are not implemented.

## Development

Requires Node.js 24+ and npm; macOS is the current desktop validation target.

```sh
npm ci
npm run dev
```

Installation bootstraps a local ignored Effect source checkout for development reference. Electron may download its runtime on first launch. Development starts the renderer and the desktop app; restart the command after changing main-process or preload code.

### Interface components

Shared controls follow shadcn/ui on Base UI and live in `src/components/ui` (Tooltip, Popover, Kbd, IconButton). Use them instead of native `title` tooltips or hand-positioned popups. Add upstream components with `npx shadcn@latest add <name>`, then adapt their colours to the app surfaces as the existing files do. Tailwind CSS 4 is set up in `src/tailwind.css` without preflight, and it scans only the paths listed there with `@source`; add a path when another file starts using utility classes. Theme tokens (`bg-popover`, `text-muted-foreground`, …) map to the palette in `src/settings/themes.css`. Never add shadcn's bare `:root` variables (`--muted`, `--accent`, `--border`, `--sidebar`, …), because those names already belong to the app palette.

```sh
npm run test:input-latency # Keystroke-to-frame timing in a large synthetic note/vault
npm run test:fold-depth # Choose visible hierarchy depth in full and focused notes; cancel, validation, and Read/Write
npm run test:focus-geometry # Focused root/control/guide alignment, deeper focus, Read/Write, and restored full-note indentation
npm run test:focus-breadcrumbs # Long focused paths, narrow/wide panes, Read/Write, and ancestor navigation
npm run test:source-scroll # Keep the visible passage when switching source/live/reading, including properties and embeds
npm run test:focus-return # Center focus returns in long/short notes and embeds; user scroll takeover, nested focus, edits, Read/Write
npm run test:focus-editing # Last-line caret, empty/new child bullets, boundary deletion, undo, tabs, and EOF
npm run test:search-stability # Background-refresh layout, result scroll, live draft counts, and stable create-page row
npm run test:focus    # Bullet/heading focus, ancestor navigation, autosave/undo, Read/Write, and source boundaries
npm run test:nested-folding # Four-space indentation: controls, guide hover/click, nested state, and Read/Write
npm run test:fold-guide-hover # Guide → fold arrow → bullet hover cleanup, expanded and collapsed
npm run test:folding   # Nested list/heading folds, guides, bulk actions, navigation, and Read/Write
npm run test:preview-click-selection # Clicks across preview layout shifts, dragging, word selection, and typing
npm run test:search    # Popup/docked search, drafts, exact jumps, external updates, keyboard and virtualization
npm run test:search-speed # Indexed search timing; SEARCH_NOTES=10000 for a larger fixture
npm run test:tag-rendering
npm run test:rename
npm run test:outline  # Outline navigation, search, depth dots, docking, split isolation, and restart
npm run check         # Type checks
npm test              # File safety and service tests
npm run test:desktop  # Build and exercise Electron with temporary vaults
npm run test:live-preview # Live editing, syntax reveal, and Markdown preservation
npm run test:menus    # Menu layering, trigger toggles, keyboard dismissal, and divider hit testing
npm run test:ribbon   # Ribbon reordering, settings, and tooltip delay/placement/drag dismissal
npm run test:tooltips # Icon-only tab tooltips, 14px text, click-through, drag dismissal, and modal dialogs
npm run test:explorer-reveal # Long-list reveal, repeated requests, sorting, collapsed ancestors, breadcrumbs
npm run test:explorer # Navigation, folder actions, bookmarks, and persistence
npm run test:property-completion # Wiki/tag suggestions in text, multiline, and list property fields
npm run test:properties # Frontmatter editing, save, and preservation
npm run test:media     # Images, audio/video, syntax editing, and attachment preservation
npm run test:drawings  # Drawing tools, bindings, pages, frames, images, export, /drawing, embeds, previews and canvas/embed performance
npm run test:embed-menu-scroll # Context-menu dismissal preserves note scroll position
npm run test:embed-stability # Retain embed previews and heights while typing above them
npm run test:markdown-compatibility # PDF crops, highlights, same-note block embeds, and bare URLs
npm run test:note-scrolling # Long-note forward/backward scrolling and pane resizing
npm run test:note-create-speed # Rapid Zettel creation and immediate autosave in a 6,000-note vault
npm run test:tag-create-speed # First-click creation latency in a 2,000-note vault
npm run test:tag-pages # Unified pages, mentions and create-on-open
npm run test:tags      # Tag catalog, completion, Properties, validation, and virtual scrolling
npm run test:markdown-pairs # Formatting pairs, selection wrapping, code, tables, undo/save
npm run test:wiki-completion # Wiki-link matching, virtualization, insertion, and table/source editing
npm run test:navigation # Back/forward history, breadcrumb folder reveal, and centered/narrow headers
npm run test:panes    # Nested docking, shared drafts, close protection, and layout restoration
npm run test:tab-move-recency # MRU source selection after menu, drag, split and layout-editor moves
npm run test:tab-drag-start # Immediate left/right insertion markers and uninterrupted feedback between tabs
npm run test:tab-tail-drop # Drop after the final tab (including overflowing upper panes), reorder, cancellation and sidebar width
npm run test:sidebar-drag # Compact drag images, insertion edges, reorder/cancel, and cross-group placement
npm run test:resize-intersections # Divider continuity at nested T/cross intersections while hovering and dragging
npm run test:pane-sizing # Reversible hide/show, native resizing while hidden, cancellation and restart
npm run test:pane-column-toggle # Whole-column targets, repeated hide/show, hidden restart and mixed visibility
npm run test:layout-history # Layout undo/redo, split/merge, resize gestures, visibility and state preservation
npm run test:pane-maximize # Window-control cutout, restore hit area and native drag regions with hidden nested panes
npm run test:pane-merge # Merge into a note without expanding unrelated stacked tools; restart and editor identity
npm run test:pane-geometry # Preview/drop bounds, invalid drops, and sidebar size stability
npm run test:first-open # First-open click-to-paint benchmark with 10,007 synthetic notes
npm run test:link-speed # Link lookup and click-to-paint benchmark in a 2,003-note vault
npm run test:link-priority # Nearby-link precedence, explicit paths, heading jumps, and ambiguity
npm run test:tabs-links # Preview/kept tabs, link routing, anchors, close protection, restoration
npm run test:table-layout # Table wrapping in Write/Read, resizing, and heading presentation
npm run test:table-interaction # Cell hit targets, caret positions, focus, and stable widths
npm run test:tables    # Table rendering, cell editing, navigation, undo, and preservation
npm run test:click-placement # Mouse placement after tables, including scrolled notes
npm run test:caret     # Empty-line caret visibility, keyboard entry, alignment, and source mode
npm run test:callouts  # Callout rendering, folding, source editing, undo/save, and narrow layout
npm run test:checkboxes # Checkbox appearance, alignment, mouse/keyboard toggles, and exact saves
npm run test:parent-enter # Collapsed-parent Enter, safe empty-sibling deletion, caret, undo, tabs, and EOF
npm run test:list-enter # Repeated Enter, unchanged child positions, focus exit, autosave, undo, and tab indentation
npm run test:list-spaces # Visible spaces, Backspace, Home, and saving across list types
npm run test:empty-lists # Empty bullets, nested deletion, forward Delete, undo, and tab indentation
npm run test:lists     # Persistent markers, nesting, keyboard behavior, and typography
npm run build         # Production renderer and desktop bundles
npm start             # Launch the built app
npm run package       # Create a local unsigned macOS .app
```

This preview saves automatically after 400 ms of idle typing, with a 2-second maximum wait during continuous typing. Tab closure, vault switching, and normal app shutdown flush pending edits. Revision conflicts and failed writes keep the app open with the edits intact. Crash recovery for edits not yet written, local history, AI drafts, and sync are not yet implemented. See the version document for the full limits.

Single-click a note or rendered link to use the preview tab. Double-click its tab or explorer row to keep it open; editing also keeps it. Command/Ctrl-click or middle-click opens a kept background tab (add Shift to focus it). Use the tab close button or Command/Ctrl-W to close. Alt-click a live-preview link to edit its source. Vault PDFs open directly in document tabs, including page/selection links. Other local document/folder links open in their native apps.

Drag any tab to reorder it, to another tab strip to move it, or to a pane edge to make a split. The pane menu provides **Split right/down**, movement, resizing, and close actions; the adjacent button maximizes/restores the group. The titlebar **Workspace views** menu reopens tools and resets the arrangement. Use ⌘\ to split right, ⇧⌘\ to split down, and F6 to move between groups. Splits showing the same note share edits. [Pane architecture and behavior](docs/pane-system.md).

Short note/file links prefer the current folder, then each parent folder up to the vault root, before falling back to a unique match elsewhere. Explicit `./`, `../`, and `/` paths are honored directly; missing explicit destinations do not fall back to unrelated files. Remaining ambiguous matches still show an error.

Typing `*`, `**`, `***`, `_`, `__`, `~~`, or backticks adds matching closing markers. Select text first to wrap it; type through a generated closer to move past it. Backspace between empty markers removes the pair. Three backticks followed by Enter create a fenced code block (an optional language name is supported). Existing bracket/quote completion and the `[[` picker remain available.

Type `#` in prose to match note pages and existing tag references; previously tagged pages rank first among comparable matches. Multiword tags use `#[[Page name]]`. In Properties, use **Add tag…**, choose a suggestion with Enter/Tab or the mouse, or press **+** to add your typed tag. Partial input is not saved as a tag until you add it. Tags support nested paths and Unicode; duplicates are ignored case-insensitively.

Run `npm run test:autosave` to check automatic saving, failure recovery, conflicts, and normal quit/restart. Run `npm run test:property-mentions` to check new-note property backlinks and `npm run test:mentions` to check linked mentions and `npm run test:unlinked-mentions` to check separation, name/alias matching, edits, and vault isolation. These use isolated desktop instances and temporary vaults.

Settings validation: `npm run test:settings` exercises a separate Electron instance with a temporary vault, including control effects, search, invalid paths, keyboard access, responsive desktop layout, and persistence across restart. `npx vitest run tests/settings.test.ts tests/vault.test.ts` checks configuration preservation, validation, and vault boundaries.

Heading alignment validation: `npm run test:heading-fold-alignment` checks H1–H6 and wrapped headings at 12/16/24px, Read/Write alignment, folding, and unchanged note text.

Read-mode layout validation: `npm run test:read-layout` checks outline jumps and repeated mode switches without shifting pane toolbars or the workspace.

Inline reveal validation: `npm run test:inline-reveal` checks plain-text editing beside links, keyboard entry, selected spans, Alt-click, and undo. `tests/live-preview.test.ts` covers boundaries and nested formatting.

Math: `$E=mc^2$` renders inline; `$$…$$` inside prose stays inline, while standalone double-dollar equations render as display math. `mk` starts inline math; `dm` starts display math. In math, try `@a`, `//`, `sq`, or `pmat`. Tab moves through fields. Configure each behavior and browse/customize shortcuts under **Settings → Math**. See [math behavior and validation](docs/math.md).

Math validation: `npm run test:math`; performance: `INPUT_MATH=1 INPUT_SECTIONS=70 INPUT_FILES=1000 INPUT_ROUNDS=6 node scripts/test-input-latency.mjs` after building. Both use disposable vaults.

Note creation and Templater compatibility: [behavior, supported expressions, and limitations](docs/note-creation.md). Run `npm run test:note-creation` for an isolated desktop workflow test.

Window chrome and ribbon regression: `npm run test:window-chrome` uses an isolated temporary vault to check top-row tabs, native-control clearance, compact status placement, configured note/template creation, daily reuse, resize, sidebar toggling and pane maximization.

Note actions (0.2.83): use the editor's **…** menu for Live preview, Reading view, Markdown source, Insert template, Save, Reveal in Files, and Delete note. Delete note is also available from file and tab context menus. It saves pending edits and moves the file to the system Trash; recover it from Trash if needed. `npm run test:delete-note` verifies these actions in a temporary vault with a simulated Trash destination. Desktop regressions share menu helpers in `scripts/note-actions.mjs`.

Right sidebar (0.2.84): the top-right toggle hides and restores Calendar/Outline together, preserving the active tab, displayed month, outline settings and sidebar width. Collapsed state survives restart. `npm run test:sidebar-toggle` checks repeated toggles, width preservation and reload restoration using a temporary vault.

Startup performance (0.2.85): vault scanning uses bounded concurrent reads and shared parsing. Run `npm run test:startup-speed` for a disposable 10,001-note opening/relaunch benchmark with immediate search verification. See [measurements and limits](docs/startup-performance.md).

Native title-bar input (0.2.86): the sidebar toggle follows draggable pane headers so macOS mouse clicks reach it. `npm run test:sidebar-toggle` checks region ordering and sidebar state; `SIDEBAR_NATIVE_REVIEW=1 node scripts/test-sidebar-toggle.mjs` leaves the isolated test app open for native mouse verification (quit it when finished).

Delete confirmation (0.2.87): all Delete note menus ask before moving a note to system Trash. The dialog shows the filename and path; Cancel is the default and Escape action. `npm run test:delete-note` covers pending confirmation, cancellation from each menu, accepted deletion and error recovery.

New tabs (0.2.151): use any pane’s tab strip + button or Cmd/Ctrl+T for a file-free launcher with New note, Daily note, Recent references, Recent notes and Recent history actions. The + stays beside the last tab after maximization and in bottom splits. Existing templates, destinations and creation preferences apply; the result fills the launcher tab. Run `npm run test:new-tab` for creation, cancellation, daily reuse, splits, maximized geometry and destination restoration checks.

In 0.2.89 the + follows the last tab in every pane, including utility panes, and opens the launcher in that pane.

Layout editing (0.2.93): the ribbon’s **Edit layout** button replaces pane contents with blue draggable tiles. Drag a pane or individual tab to an edge to split, or to the center to combine tabs; drag any shared pane edge to resize. Full-length edge targets stay reachable away from floating controls; the outside window boundary stays fixed. Toggle again or choose Done to return. Space picks a pane/tab, Tab selects a destination, arrows place beside it, Enter combines, and Escape cancels then exits. Arrow keys resize a focused edge, with Shift for smaller steps; Alt + arrows remain available on pane/tab controls. Escape also cancels a resize preview. Run `npm run test:layout-editor` for movement, resizing, inert content, draft/scroll preservation, and restart restoration.

Layout history (0.2.106): in Edit layout, use **Ctrl+Z / Cmd+Z** to undo and **Ctrl+Shift+Z / Cmd+Shift+Z** to redo, or use the toolbar buttons. Moves, splits, merges, resizing and showing hidden panes are reversible, with one step per completed drag. History holds the last 50 changes in the current editing session; Done retains the final layout and clears history. Note text and its undo history remain separate.

Interaction responsiveness (0.2.107): reuse Calendar labels and unchanged mention ordering, avoid repeated vault searches during typing, skip ordinary links when collecting PDF annotations, and reconcile hidden editor copies when shown. Typing tests now reject input stalls above 50 ms. Run `INPUT_PDF=1 INPUT_SEARCH=1 INPUT_UNLINKED=1 npm run test:input-latency` for a split PDF/editor with search and mentions, and `SCROLL_FILES=10000 SCROLL_BACKGROUND_SAVE=1 npm run test:note-scrolling` for scroll-frame checks during autosave. See [measurements and workload limits](docs/input-performance.md).


Pane toggle targets (0.2.92): right-click either pane toggle button to choose which pane it hides and shows. The menu lists all panes, including hidden ones, with their tabs and a check beside the current target. Each button remembers its own choice across restarts; both can target the same pane. Shift+F10 or Alt+Down opens the chooser from the keyboard. Run `npm run test:pane-toggle-targets` for binding, visibility, keyboard, movement and persistence checks.

Column toggle targets (0.2.105): the same chooser now includes columns of vertically stacked panes, labeled by their contents. Choose the Calendar + Files column to hide/show both together while retaining its width, internal split, tabs and editor state. Individual pane targets remain available. Bindings and hidden columns survive restart; a partly hidden column hides its remaining panes on the next click and shows all members on the following click. Run `npm run test:pane-column-toggle`.

Pane sizing (0.2.95): hidden panes retain their intended sizes. Their neighboring panes temporarily fill the space, and reopening restores the arrangement regardless of toggle order. Resizing while a pane is hidden remains saved. Normal dividers, layout-mode edges and menu controls share the same boundary behavior; nested resizing keeps the opposite edge fixed. If there is insufficient room to reveal a pane, enlarge the window or hide another pane.

Bullet fold alignment: `npm run test:bullet-fold-alignment` checks nested/wrapped lists in live preview and reading view, expanded/collapsed, at multiple font sizes and line heights.

PDFs: open a `.pdf` from Files or a note link. Use the toolbar for thumbnails/outline, page navigation, editable zoom, rotation, search and scroll/spread modes. Choose a highlight color and copy format, or drag a rectangular area to copy its source link. **Annotate in note** creates a unique note for the capture and your comment; the PDF sidebar lists linked annotations and displays their highlights. Select text and choose **Copy quote**, then paste into a note; the included source link returns to the highlighted passage. **Copy link** captures the selection or current page. Page and zoom restore per pane. PDFs default to dark pages and images; the moon button restores original colors and remembers your choice per pane. Original PDFs are unchanged. See [PDF support and limits](docs/pdf.md). Validate with `npm run test:pdf`, `PDF_GEOMETRY_STRESS=1 npm run test:pdf-highlights`, and `npm run test:pdf-highlight-scroll`.

Filename responsiveness (0.2.108): rename updates the file, tab, breadcrumb and explorer together without rereading/reparsing every unchanged note. Run `npm run test:rename-speed` for the 10,000-note desktop timing regression, and `npm run test:rename` for edit/cancel, conflicts, unsaved text, link repair and split-pane/history checks. See [rename measurements and safety checks](docs/rename-performance.md).

### Desktop tests stay in the background

Desktop regressions use isolated `SECOND_BRAIN_TEST_DATA` and now launch hidden,
non-focusable windows by default, with no extra macOS Dock icon. Rendering and
animation timers stay enabled so Playwright can still type, scroll, resize, and
take screenshots. This works for development and packaged app launches.

Run `npm run test:background-launch` to verify this behavior. For an intentional
visible/native review only, use `SECOND_BRAIN_TEST_VISIBLE=1 node scripts/<test>.mjs`.
The optional `MAXIMIZE_NATIVE_REVIEW` workflow also requires that visible opt-in.
Do not enable visible mode during routine agent validation. Native focus, OS
window controls, menu accelerators and foreground performance measurements need
an explicitly visible review; background timing results are not evidence of
foreground/compositor latency. Normal user launches retain their usual behavior.

These test settings use Electron's documented [hidden rendering and background
throttling controls](https://www.electronjs.org/docs/latest/api/browser-window)
and [macOS accessory activation policy](https://www.electronjs.org/docs/latest/api/app#appsetactivationpolicypolicy-macos).

Appearance settings include Second Brain, Tokyo Night, Gruvbox Dark, and Solarized Dark. Live-preview headings are compact and uniform; reading view retains its heading hierarchy. See [theme behavior and sources](docs/theme-references.md). Validate with `npm run test:themes`.

Startup workspace preservation (0.2.144): reopening restores the saved workspace without automatically opening or creating today’s daily note. Legacy startup settings are ignored. Run `npm run test:startup-workspace` for hidden vault-open/restart and explicit daily-note checks.

Theme contrast (0.2.150): `npm run test:themes` includes hidden desktop contrast checks for mentions, Outline, Calendar, pane tabs, search/activity lists, note-link pickers, file-tree rows and ribbon hover in every registered theme. `npm run test:theme-contrast` runs those checks alone. New themes must pass the shared text/hover/focus/selection contract; see [coverage, thresholds and pinned document-color exceptions](docs/theme-contrast.md).

Tab movement (0.2.152): moving the active tab into another pane or a new split selects the source pane’s most recently viewed remaining tab, using the same rule as closing. If no remaining tab has viewing history, select the immediate left neighbor, then the right. Inactive moves and same-pane reordering retain the selection. Validate with `npm run test:tab-move-recency`.

File browser operations (0.2.157): select multiple files/folders with Cmd/Ctrl-click or Shift, then move, copy, cut/paste, duplicate, or move them to system Trash. Use the context menu or standard keyboard shortcuts. Folder operations include their contents and maintain resolved note links. New note and New folder use the selected folder; the filter narrows the visible tree.

Drag onto a folder or any file inside an expanded folder to move there. The top edge, blank space, and left gutter target the vault root without an extra root row. Hold Option on macOS (Ctrl elsewhere) to copy. The temporary drag label shows the destination.

Undo/Redo buttons and Cmd/Ctrl+Z / Shift+Cmd/Ctrl+Z work while the file manager has focus. One bulk action is one undo step, with up to 50 steps per vault during the current app session. Undo refuses to overwrite subsequent edits or newly added files. External OS imports and cross-vault clipboard transfers are not included.

Validation: `npx vitest run tests/file-operations.test.ts tests/file-move.test.ts tests/rename.test.ts tests/explorer.test.ts tests/navigation.test.ts tests/vault.test.ts` and `npm run test:explorer-bulk`. Desktop checks use a hidden app and temporary vault; captures are saved under `release/screenshots/explorer-bulk*.png`.

Applications launcher (0.2.158): New tab / Cmd+T opens a searchable icon grid of the workspace’s built-in apps. Filter by Notes, Explore, Organize or System. Arrow keys navigate the grid; Enter in search launches the first enabled match. Tools replace the launcher in its pane; Settings opens its existing dialog. Existing note templates and daily-note preferences still apply.

Validation: `npm run test:app-launcher` checks search, categories, keyboard navigation, pane destinations, narrow layout and every theme’s app-label/icon contrast. `npm run test:new-tab` checks creation, tab identity, splits and restoration. Both use hidden test windows and isolated vaults.

Explorer drag feedback (0.2.159): only the destination folder row is highlighted. `npm run test:explorer-drop-feedback` checks expanded/nested destinations, root feedback and cancellation in a hidden temporary vault.

Blank writing-area focus (0.2.160): clicking below a short note focuses the end for immediate typing. Validate using `npm run test:editor-bottom-focus` in a hidden temporary vault.

Ribbon customization (0.2.163): click and hold an icon to drag it to a new position. Right-click the ribbon and choose **Configure ribbon…**, or open **Settings → Ribbon**, to drag apps between the vertical ribbon preview and the Available apps collection, arrange their order, or reset defaults. Flexible space separates top and bottom controls. Preferences are saved per vault. Focused ribbon buttons also support Alt+Up/Down. Validate with `npm run test:ribbon` and `npx vitest run tests/ribbon.test.ts`; desktop checks run hidden with an isolated vault.

Ribbon drag preview (0.2.164): the held icon follows the cursor beside an empty slot. Neighboring icons move aside before release; Escape or an outside drop restores the original order. `npm run test:ribbon` also checks live slot movement, stability and cancellation across both ribbon groups.

Visual ribbon builder (0.2.165): Settings → Ribbon previews the vertical ribbon beside a labeled app collection. Drag apps onto the ribbon, arrange them, or drag them back to remove them. Click an icon for Add/Remove controls; Alt+arrow keys reorder and Delete adds/removes a focused icon. Files, Calendar, Outline, Bookmarks, Recent history and Recent references are available to add without changing existing layouts. `npm run test:ribbon` checks cross-region drag/drop, cancel, keyboard, search, save failure, persistence, all-hidden recovery and four themes.

Ribbon settings refinement (0.2.166): compact available-action tiles keep a fixed catalog order. Drag onto the ribbon to add/reorder, or back to remove. The preview visibly separates top/bottom controls, and a dragged icon follows the cursor above the settings dialog. `node scripts/test-ribbon.mjs` checks catalog stability, compact geometry, flexible space, drag visibility and existing persistence/cancellation flows in a hidden temporary-vault window.

Ribbon responsiveness (0.2.167): settings use one pointer-following icon without a system drag preview, stable placement while saves complete, continuous drag-edge scrolling, visible-item keyboard ordering, and restored focus. Hidden-window checks include cross-region Escape, the next click after cancellation, slow-save rollback, and long-ribbon scrolling.

### Vault graph (0.2.168)

Open **New tab → Vault graph** to explore note connections. Click a note to open it; Shift-click to explore nearby notes. Pan, zoom, filter, include tags, or use the note list for keyboard navigation. See [graph behavior and validation](docs/vault-graph.md). Run `npm run test:graph` for the hidden desktop regression and `npx vitest run tests/graph.test.ts` for graph projection checks.

### Ebook reader

Open **New tab → Ebook reader** to browse EPUBs in the vault, or open an `.epub` directly in Files. The library shows Continue reading, covers, titles, authors and progress. In the reader, chrome appears near the pane edges; side chevrons and the outer thirds change chapters, arrow/Page keys turn pages, and **Aa** holds reader settings. Select text to highlight it: the first highlight creates one Markdown note per book (inbox by default; Settings → Notes & templates → Book highlights folder), with comments added inline in the reader. See [EPUB architecture and scope](docs/epub-reader.md). Validate with `npm run test:epub`, `npm run test:epub-resize`, `npm run test:epub-taps`, `npm run test:epub-chapters` and `npm run test:epub-highlights` (isolated hidden test apps).
