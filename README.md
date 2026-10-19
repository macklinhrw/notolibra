# AI Second Brain

Preview **0.2.136** adds **Recent notes** and **References** ribbon screens. Browse edited/created notes and popular/recent references in searchable 25-row pages. Links and tags resolve to the same note and share counts; missing tag pages remain browseable. New reference activity is tracked locally; older history uses last-edit fallback dates, with **Date unknown** only when no usable date is available. Validation: `npm run test:activity`, `npx vitest run tests/activity.test.ts tests/activity-worker.test.ts tests/knowledge.test.ts`.

A Markdown knowledge workspace shared by a human and AI. The initial experience combines an Obsidian/Logseq-style editor, a T3 Code-style AI interface, and flexible dockable panes.

**Status:** version 0.2.209 adds **Feeds**, an RSS and Atom reader. **Discover** searches Feedly's and Apple Podcasts' directories and a built-in collection, previews a feed's latest posts, flags inactive feeds, and can follow a site that has no feed (such as paulgraham.com) by watching its page for new links. Paste an address or import OPML too; read sanitized articles in your note typography, star them, play podcast episodes, and **Save as note** to keep an article as Markdown. Subscriptions are an editable note, `Feeds/Subscriptions.md`, and saved articles go in a folder per feed (see [Feeds](docs/feeds.md); validate with `npm run test:feeds`). Version 0.2.208 adds a **Pomodoro** applet: focus sessions with short and long breaks, started from the ribbon, New tab or any task's menu in Tasks (**Start focus**). A small floating timer keeps the countdown in view while you work, each phase ends on time with the chime and a notification, and each day's finished sessions are written to one note in the `Pomodoro` folder, such as `Pomodoro/2026-09-27 Pomodoro.md` (see [Pomodoro](docs/pomodoro.md); validate with `npm run test:pomodoro`). Version 0.2.207 adds a **notification bell** to the ribbon and **`@reminder`** in notes: type `@reminder in 10 minutes check the oven` and it becomes a reminder that rings the bell (and your computer's notifications) when due and shows in Schedule. Due tasks from the Tasks applet notify too (see [Notifications and reminders](docs/notifications.md); validate with `npm run test:notifications`). Version 0.2.206 adds **Tasks**, a Todoist-style task manager (Inbox, Today, Upcoming, projects with sections and sub-tasks, labels, recurring tasks and Todoist's quick-add language), and **Schedule**, a Google Calendar–style day/week/month view where tasks are dragged onto times and resized. Tasks are Markdown in the `Tasks` folder (see [Tasks and Schedule](docs/tasks.md); validate with `npm run test:tasks`). Version 0.2.205 starts every new note with the Unique Note properties (`date`, `tags`, `aliases`, and `related` linking to today's daily note; only unique notes are tagged `unique-note`). This covers pages from links and tags, named notes, drawings, book notes, conversation notes, PDF captures and File explorer notes; daily and other periodic notes keep their own templates (see [note creation](docs/note-creation.md#new-note-properties-02205)). Version 0.2.204 makes the Ebook reader's sidebar a drawer that slides over the page without moving or reflowing the text, closes when you choose a chapter, bookmark or note, and adds a **Notes** tab listing the book's highlights with their colours and comments (validate with `npm run test:epub-bookmarks` and `npm run test:epub-highlights`). Version 0.2.203 gives the Ebook reader's sidebar its own column: the progress bar, status line and toolbar sit beside it instead of over it, the sidebar's header holds its hide button and the Contents/Bookmarks tabs (nothing floats above it), the book-note button joins Bookmark and **Aa** at the top right, and clicking away from the sidebar (on the page or another pane) closes it without turning the page (validate with `npm run test:epub-bookmarks`). Version 0.2.202 adds page bookmarks to the Ebook reader (the bookmark button at the top right; a Bookmarks list beside Contents) and gives every book its own folder of notes, `Book notes/<Book title>/` by default (Settings → Notes & templates → Books folder), holding its highlights note and its bookmarks note (validate with `npm run test:epub-bookmarks`). It also carries the reader and pane changes packaged alongside 0.2.200–0.2.201: clicks in a page's outer thirds turn pages (the side chevrons still jump chapters), a tab can be dropped on the empty strip beside a top-row pane's tabs, the book note opens in the nearest pane holding notes, and a highlight's source link ends its bullet in parentheses (validate with `npm run test:epub-taps`, `npm run test:pane-drag-surfaces` and `npm run test:epub-highlights`). Version 0.2.201 renders math in drawing text: `$…$` inline and `$$…$$` display formulas, chemistry and the note editor's math typing, drawn identically on the canvas, in embeds and in exports (see [drawings](docs/drawings.md#math-02201)). Version 0.2.200 renders Markdown in drawing text: text, sticky notes and labels show bold, italics, highlights, code, headings, lists, checkboxes, quotes, links and tags, and editing uses the note editor's live preview (syntax appears only around the caret). Click a checkbox on the canvas to tick it; select a text to open its links. Links and tags in drawing text count as linked mentions and survive renames (see [drawings](docs/drawings.md#text-is-markdown-02200)). Version 0.2.199 lets a divider push past a pane at its minimum size: with Calendar and Files stacked in a row, Files at its minimum no longer stops the row's lower divider, and Calendar gives way until it too reaches its minimum (validate with `npm run test:pane-resize-push`). Version 0.2.198 fixes dragging a tab or pane over an open book: dropping it on the book's page now places it where the preview shows (validate with `npm run test:pane-drag-surfaces`). Version 0.2.197 inks drawing strokes like tldraw: each line's inner edge stays true to the shape while its outer edge swells, so thickness varies naturally, and edges are straight (no bend). Version 0.2.195 fixed off-centre highlights in the drawing style panel. Version 0.2.194 refined drawing strokes. Version 0.2.193 gives drawings a single stroke style: clean lines with a faint hand-drawn wobble (the separate hand-drawn/solid choice is gone; dashed and dotted remain). Version 0.2.192 removes the thin focus lines around focused tabs and pane surfaces (drawing canvas, PDF, book, graph, note title); buttons and fields keep their keyboard focus rings (validate with `npm run test:focus-rings`). Version 0.2.191 lets you resize embeds: right-click an image, drawing, PDF region or video in a note and choose **Resize**, then drag an edge or corner (the aspect ratio is kept) or use the arrow keys; the size is saved as Obsidian's `|width` (validate with `npm run test:embed-resize`). Version 0.2.190 makes clicking an embed (drawing, PDF region or block) show and focus its file's tab when it's already open anywhere, instead of opening another; timestamped drawing embeds render correctly, and `/drawing` focuses the new drawing. Version 0.2.189 keeps chat quotes from becoming reader highlights: saved conversations cite PDF pages and book passages with plain links. Version 0.2.188 always saves each chat as a Markdown note in `Conversations/`, automatically: appended turn by turn, your edits to the note kept, a deleted note written again, older chats backfilled (folder in Settings → Notes & templates). Version 0.2.187 introduced conversation notes. Version 0.2.186 brings drawings to tldraw's core feature set: 19 shapes with labels, sticky notes, highlighter, frames, images, multi-point lines, arrows that bind to shapes and curve, rotation, groups, locking, alignment, snapping and grid, pages, a context menu, links from shapes to notes or URLs, PNG/SVG export and a shortcuts dialog (`?`). Type `/drawing` in a note to create and embed a drawing, or embed one frame with `![[Drawing#Frame name]]`. Version 0.2.185 adds **Drawings**: New tab → **Drawing** opens a tldraw-style canvas (pen with pressure, shapes, arrows, text, eraser, styles, undo) saved as an ordinary Markdown note in your inbox. Embed one with `![[Drawing name]]` to show a preview in any note; click it to open the canvas. Previews are cached images rendered off the main thread, so a note with a hundred drawings still scrolls at full frame rate (see [drawings](docs/drawings.md); validate with `npm run test:drawings`). Version 0.2.184 adds an AI **Chat** pane using the Codex CLI on this computer: streamed replies with a work log, approvals and history; `@` to attach notes, PDFs and books; ⌘L to quote a selection from a note, PDF or book; and reader tools that let Codex read any PDF page or book chapter and see what you have open (see [AI chat](docs/ai-chat.md); validate with `npm run test:chat`, which uses a fake Codex). Version 0.2.140 shows reference dates without the Estimated prefix. Version 0.2.139 keeps the active tab fully visible after closing tabs, including narrow panes (validate with `npm run test:tab-strip-close`). Version 0.2.138 sorts older references using clearly labeled estimates from the referring note’s last edit, puts unknown dates last, and records references discovered after reopening. Version 0.2.137 adds Open tabs in the ⌘K search palette, with direct ⌘⇧K access across all panes (validate with `npm run test:open-tabs`). Version 0.2.136 adds the activity browsers described above. Version 0.2.135 favors matching open notes and then recently created notes in wiki/page-tag suggestions (validate with `npm run test:completion-ranking`). Version 0.2.134 preserves the editor session and scroll position when renaming a note (validate with `npm run test:rename-scroll`). Version 0.2.133 fixes inherited bullet spacing so a new bullet indents on the first Tab and deletes in one press (validate with `npm run test:bullet-continuation`). Version 0.2.132 lets consecutive hyphens form Markdown dividers without inserting bullet spacing (validate with `npm run test:typed-divider`). Version 0.2.131 preserves bullet Markdown when pasting after an empty marker (validate with `npm run test:bullet-paste`). Version 0.2.130 selects the most recently viewed surviving tab when closing the active tab, falling back to the tab on its left (validate with `npm run test:tab-close-recency`). Version 0.2.129 restores the visible note position after opening a PDF embed and navigating back (validate with `npm run test:pdf-back-scroll`). Version 0.2.128 fixes selection gaps on wrapped embed source text after scrolling (validate with `npm run test:embed-selection`). Version 0.2.127 gives long embedded-source titles proper ellipsis overflow (validate with `npm run test:embed-title`). Version 0.2.126 keeps reference counts stable when returning from block editing to preview. Version 0.2.125 fixes clipped block-reference popovers. Version 0.2.124 makes block sources directly editable with the normal live-preview editor and autosave. Version 0.2.123 added unfilled dotted PDF region outlines and softer text highlights. Version 0.2.122 introduced durable block references, editable source embeds, slash commands and a persistent worker-owned knowledge index. See [block workflows and architecture](docs/block-system.md).

Type `/` for commands or `((` to choose a block. Validate the block workflow with `npm run test:blocks`; the test uses a temporary vault and hidden window. Validate reference popup text and clipping with `npm run test:block-reference-popover`.

Design first for Macklin's daily use. Desktop comes first in Electron, using T3 Code's CLI/server integration and Effect approach. Android and personal sync follow as high priorities. The application is proprietary for now, and hosted end-to-end encrypted sync is the paid offering. The local app remains usable without a subscription.

## Start here

PDF annotation browsing: click a note-linked highlight to see its source notes. The PDF sidebar supports page/source grouping, search, type/current-page filters, passage jumps, and opening the exact note reference. Drag its divider to resize; widths persist per pane. Validate with `npm run test:pdf-annotations`.

- [Product design specification](docs/product-design.md) — confirmed behavior, scope, acceptance scenarios, architecture references, and unresolved engineering questions. This is the repository's working product specification.
- [Cross-platform core proposal](docs/cross-platform-core.md) — proposed, not confirmed: a gpui (Rust) core with downloadable applets and a Chromium browser component.
- [Native prototype](native/README.md) — the proposal's first prototype: gpui (Rust) with a browser pane on our own Chromium build, NotolibraEngine (it replaced CEF on October 18, 2026). Build and run, with an engine build in place: `cd native && cargo build && cargo run -p bundle && open bundle/notolibra-native.app`.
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
npm run test:notifications # Bell, completing/snoozing, @reminder menu and composer, chips, due reminder and system notification, Schedule
npm run test:schedule-groups # Crowded Schedule clusters group into a card that lists every item; day view spreads them out
npm run test:feeds   # Feed discovery, the Subscriptions note, reading and sanitizing, stars, Save as note, refresh, mark all read, OPML, podcast audio
npm run test:pavilion # Immortal Pavilion v2: the rite, gathering, the gate rite, an expedition (map, battle, spoils and more), the Chronicle, Codex and Ledger
npm run test:pavilion-scenes # Immortal Pavilion v2's every scene through a test-only loader: late realms, forged foes, waves, summons, strikes, pressure, the lord, the tribulation and breakthrough, the Codex; PAVILION_SCENES=battle,codex runs some
npm run test:pomodoro # Timer phases on time, notification and chime, per-day log note, floating timer, Start focus from Tasks
npm run test:tasks     # Tasks views, quick add, recurrence, task dialog, drag moves; Schedule move/resize/tray/create, month view, restart
npm run test:task-routines # Task ids, routine occurrences, per-day completion/skip/move, Reset day, completion log, sync with a stand-in hub
npm run test:drawings  # Drawing tools, bindings, pages, frames, images, Markdown text, export, /drawing, embeds, previews and canvas/embed performance
npm run test:drawing-live-embeds # Edit a drawing beside 160 of its embeds: smooth drawing, no blank embeds, fast refresh
npm run test:embed-resize   # Right-click → Resize images, drawings and video: aspect-locked handles, arrow keys, undo, reset
npm run test:focus-rings    # Tabs and pane surfaces draw no focus ring; buttons keep theirs
npm run test:pane-drag-surfaces # Tabs dropped on a book's page or an empty top-row tab strip place where previewed
npm run test:pane-resize-push  # Dividers push past panes at their minimum size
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

Theme contrast (0.2.150): `npm run test:themes` includes hidden desktop contrast checks for mentions, Outline, Calendar, pane tabs, search/activity lists, note-link pickers, file-tree rows and ribbon hover in every registered theme. `npm run test:theme-contrast` runs those checks alone. Since 0.2.210 both also run a sweep of every visible text element, placeholder and icon-only control in every launcher applet and Settings section, at rest and hovered, with a ledger of known failures awaiting palette decisions. New themes must pass the shared text/hover/focus/selection contract; see [coverage, thresholds and pinned document-color exceptions](docs/theme-contrast.md).

Tab movement (0.2.152): moving the active tab into another pane or a new split selects the source pane’s most recently viewed remaining tab, using the same rule as closing. If no remaining tab has viewing history, select the immediate left neighbor, then the right. Inactive moves and same-pane reordering retain the selection. Validate with `npm run test:tab-move-recency`.

File browser operations (0.2.157): select multiple files/folders with Cmd/Ctrl-click or Shift, then move, copy, cut/paste, duplicate, or move them to system Trash. Use the context menu or standard keyboard shortcuts. Folder operations include their contents and maintain resolved note links. New note and New folder use the selected folder; the filter narrows the visible tree.

Drag onto a folder or any file inside an expanded folder to move there. The top edge, blank space, and left gutter target the vault root without an extra root row. Hold Option on macOS (Ctrl elsewhere) to copy. The temporary drag label shows the destination.

Undo/Redo buttons and Cmd/Ctrl+Z / Shift+Cmd/Ctrl+Z work while the file manager has focus. One bulk action is one undo step, with up to 50 steps per vault during the current app session. Undo refuses to overwrite subsequent edits or newly added files. External OS imports and cross-vault clipboard transfers are not included.

Validation: `npx vitest run tests/file-operations.test.ts tests/file-move.test.ts tests/rename.test.ts tests/explorer.test.ts tests/navigation.test.ts tests/vault.test.ts` and `npm run test:explorer-bulk`. Desktop checks use a hidden app and temporary vault; captures are saved under `release/screenshots/explorer-bulk*.png`.

Applet launcher (0.2.158): New tab / Cmd+T opens a searchable icon grid of the workspace’s built-in applets. Filter by Notes, Explore, Organize or System. Arrow keys navigate the grid; Enter in search launches the first enabled match. Tools replace the launcher in its pane; Settings opens its existing dialog. Existing note templates and daily-note preferences still apply.

Validation: `npm run test:applet-launcher` checks search, categories, keyboard navigation, pane destinations, narrow layout and every theme’s applet-label/icon contrast. `npm run test:new-tab` checks creation, tab identity, splits and restoration. Both use hidden test windows and isolated vaults.

Workspaces and tab unloading (October 3, 2026): separate sets of tabs per workspace, switched from the ribbon or with ⌃⌥Q / ⌃⌥E, and hidden tabs unloaded after a set time. See docs/workspaces.md. Validation: `npm run test:workspaces`.

Immortal Pavilion applet (October 5, 2026; a game prototype since October 6): a single-player progression autobattler in the 3D scene of a nine-tiered pagoda above a sea of clouds. Focus sessions, completed tasks and (once synced) Macklin Life workouts feed your cultivation; trials are fought by porcelain figurines on a hex dais. Design: docs/pavilion-game-design.md; the original scene is kept in `src/pavilion/scene-v1` (docs/immortal-pavilion.md). Models are generated in Blender: `npm run models:pavilion` (the world) and `npm run models:figures` (figurines, dais, fortune altar, artifacts). Since the v2 redesign (October 6–7, 2026; docs/pavilion-v2-design.md) the applet loads `src/pavilion/ui2`, with the game in `src/pavilion/game2` and the prototype kept in `src/pavilion/prototype-v1`. Balance: `node scripts/pavilion/run.mjs expedition [--runs 200] [--policy all] [--realm N] [--curve]` plays whole expeditions with bots (`--realm` with that realm's player progress, `--curve` realms 1–9 against the difficulty curve) and writes docs/pavilion-v2-balance.md. Content forge: `node scripts/pavilion/run.mjs forge [--batch id] [--quick]` tests candidate content in `src/pavilion/game2/candidates/batches/` and writes docs/pavilion-v2-candidates.md; one round of the content factory is `node scripts/pavilion/run.mjs forge --promote --gate --gaps --json out/gaps.json` (docs/pavilion-v2-forge.md, the factory loop). Validation: `npx vitest run tests/pavilion-v2-*.test.ts tests/pavilion-prototype-v1.test.ts tests/pavilion-scene-v1.test.ts` (tests/pavilion-v2-ui-content.test.ts sweeps every catalog item, forged ones included, through the interface's content layer), `npm run test:pavilion` (a first session played through) and `npm run test:pavilion-scenes` (every scene, opened directly by `src/pavilion/ui2/debug-scenes.ts`, which loads only when the preload sees `SECOND_BRAIN_TEST_DATA`; screenshots `release/screenshots/pavilion-v2-scene-*.png`).

Merging note changes (October 14, 2026): a note's draft and its file are replicas of Tessera's text CRDT (`src/text`), so a file changed by another program while you have unsaved edits merges with them, overlapping edits included (both sides' text is kept). Agents' edits are to be approved through the future draft review (accept all by default); people's edits never are. Groundwork for multi-person editing. See docs/note-merging.md. Validation: `npx vitest run tests/note-replica.test.ts` and `npm run test:note-merge`.

Code applet (October 14, 2026): a code editor ported from Tessera, with tree-sitter highlighting for 13 languages and language servers (TypeScript and Pyright built in; gopls, rust-analyzer, clangd and jdtls when installed). Links and Files open code files in it (Settings → Code), and its start page creates files in the Code folder. See docs/code.md. Validation: `npx vitest run tests/code-*.test.ts` and `npm run test:code`.

Library applet (October 13, 2026): an Eagle-style library of images and files kept as a Markdown note with its files in the vault: folders, smart folders, tags, ratings, colours, search, filters, a viewer, and Eagle library import. See docs/library.md. Validation: `npx vitest run tests/library.test.ts` and `npm run test:library`.

Artboard applet (October 13, 2026): a PureRef-style reference board of images, notes, ink and groups, saved as a Markdown note in the Artboards folder, with crop, arrange, align, normalize, focus, slideshow and colour/pixel readouts, embeddable in notes. See docs/artboard.md. Validation: `npx vitest run tests/artboard.test.ts` and `npm run test:artboard`.

Piano applet (October 12, 2026): a keyboard that lights up with what you play on a MIDI keyboard, names the chord, and records takes to the Piano folder as a plain-text note list. See docs/piano.md. Validation: `npx vitest run tests/piano.test.ts` and `npm run test:piano`.

Timer applet (October 2, 2026): countdown timers from a typed length or a preset, with a notification and a repeating chime until dismissed. See docs/timer.md. Validation: `npx vitest run tests/timer.test.ts` and `npm run test:timer`.

Terminal applet (October 2, 2026): a login shell in the vault folder, opened from the applet launcher or the ribbon; selections and whole terminals go to chat. See docs/terminal.md. Validation: `npx vitest run tests/terminal-service.test.ts` and `npm run test:terminal`, which also checks code block highlighting (docs/markdown-compatibility.md).

Explorer drag feedback (0.2.159): only the destination folder row is highlighted. `npm run test:explorer-drop-feedback` checks expanded/nested destinations, root feedback and cancellation in a hidden temporary vault.

Blank writing-area focus (0.2.160): clicking below a short note focuses the end for immediate typing. Validate using `npm run test:editor-bottom-focus` in a hidden temporary vault.

Ribbon customization (0.2.163): click and hold an icon to drag it to a new position. Right-click the ribbon and choose **Configure ribbon…**, or open **Settings → Ribbon**, to drag applets between the vertical ribbon preview and the Available applets collection, arrange their order, or reset defaults. Flexible space separates top and bottom controls. Preferences are saved per vault. Focused ribbon buttons also support Alt+Up/Down. Validate with `npm run test:ribbon` and `npx vitest run tests/ribbon.test.ts`; desktop checks run hidden with an isolated vault.

Ribbon drag preview (0.2.164): the held icon follows the cursor beside an empty slot. Neighboring icons move aside before release; Escape or an outside drop restores the original order. `npm run test:ribbon` also checks live slot movement, stability and cancellation across both ribbon groups.

Visual ribbon builder (0.2.165): Settings → Ribbon previews the vertical ribbon beside a labeled app collection. Drag apps onto the ribbon, arrange them, or drag them back to remove them. Click an icon for Add/Remove controls; Alt+arrow keys reorder and Delete adds/removes a focused icon. Files, Calendar, Outline, Bookmarks, Recent history and Recent references are available to add without changing existing layouts. `npm run test:ribbon` checks cross-region drag/drop, cancel, keyboard, search, save failure, persistence, all-hidden recovery and four themes.

Ribbon settings refinement (0.2.166): compact available-action tiles keep a fixed catalog order. Drag onto the ribbon to add/reorder, or back to remove. The preview visibly separates top/bottom controls, and a dragged icon follows the cursor above the settings dialog. `node scripts/test-ribbon.mjs` checks catalog stability, compact geometry, flexible space, drag visibility and existing persistence/cancellation flows in a hidden temporary-vault window.

Ribbon responsiveness (0.2.167): settings use one pointer-following icon without a system drag preview, stable placement while saves complete, continuous drag-edge scrolling, visible-item keyboard ordering, and restored focus. Hidden-window checks include cross-region Escape, the next click after cancellation, slow-save rollback, and long-ribbon scrolling.

### Vault graph (0.2.168)

Open **New tab → Vault graph** to explore note connections. Click a note to open it; Shift-click to explore nearby notes. Pan, zoom, filter, include tags, or use the note list for keyboard navigation. See [graph behavior and validation](docs/vault-graph.md). Run `npm run test:graph` for the hidden desktop regression and `npx vitest run tests/graph.test.ts` for graph projection checks.

### Tasks and Schedule

Open **New tab → Tasks** for a Todoist-style task list, or **Schedule** for a calendar of your tasks. Press `q` or **Add task** and type naturally: `Call dentist tomorrow 3pm for 30 min p1 #Home @phone`. The Inbox and each project are ordinary Markdown notes in `Tasks/` (Settings → Notes & templates → Tasks folder), with `##` sections, nested sub-tasks and Obsidian Tasks-style fields (`📅 2026-09-27 🔁 every week ⏫`, plus `⏰ 15:00 ⏱ 30m`). In Schedule, drag tasks between times and days, drag a block's bottom edge to change its duration, and drag on an empty slot to create a task.

Tasks and the schedule are one system: Schedule is the Tasks applet's **Calendar** view, and Today shows your list beside the day's timeline. A timed repeating task is a routine. Check off, skip or move a single day's occurrence, and change "only this day", "this and following" or "every day". **Re-plan** pushes, packs or squeezes the rest of the day. Tasks carry stable `🆔` ids. Completions are logged per day in `Tasks/Log/`, and Settings → Tasks can sync everything with Macklin Life. See [Tasks and Schedule](docs/tasks.md); validate with `npm run test:tasks` and `npm run test:task-routines`.

### Notifications and reminders

The bell in the ribbon lists due tasks and reminders; a badge counts new ones. Complete a task, mark a reminder done, or snooze either. In any note, type `@` and choose **Reminder**, then write naturally, such as `@reminder tomorrow 9am call the bank` or `@reminder every weekday at 8:30 stand-up`. Press Enter to set it: the note keeps the absolute time (`@reminder 2026-09-28 09:00 call the bank`), shown as a chip. Reminders also appear in Schedule, where dragging one changes its time. Settings → Notifications turns system notifications and due-task notifications on or off and sets the all-day time. See [Notifications and reminders](docs/notifications.md); validate with `npm run test:notifications`.

### Feeds

Open **Feeds** from the ribbon or New tab and use **Discover**: search by name or topic (Feedly, Apple Podcasts and a built-in collection), paste a website address, preview a feed's latest posts, and **Follow**. Sites without a feed can be followed as a page, so new links arrive as articles; **Import OPML…** brings subscriptions from another reader. Articles list newest first (Unread or All); the reader shows them in your note typography, plays podcast episodes, and offers Star, Mark as read, Open original and **Save as note**, which writes the article as Markdown to `Feeds/<Feed>/<Title>.md` with its source. Keys: `j`/`k` move, `s` star, `m` read, `o` open original, `⇧A` mark all read. Subscriptions are the note `Feeds/Subscriptions.md` (`- [Title](address)` lines, `##` headings as folders), so you can edit them by hand; the folder is in Settings → Notes & templates. Feeds refresh while the app is open. See [Feeds](docs/feeds.md); validate with `npm run test:feeds`.

### Pomodoro

Open **Pomodoro** from the ribbon or New tab, or choose **Start focus** in a task's menu in Tasks. Focus for 25 minutes, then take a 5-minute break, with a 15-minute break after every fourth session; the lengths and automatic starts are in Settings → Pomodoro. While a session runs, a small timer floats over your notes (drag it anywhere; click it to open the applet), and the ribbon icon shows the minutes left. Each finished focus session is added as `- 🍅 09:00–09:25 Write the report` to that day's note in the Pomodoro folder (`Pomodoro/2026-09-27 Pomodoro.md`; Settings → Notes & templates → Pomodoro folder), which is linked to the daily note; the applet's Today list and week chart read it back. See [Pomodoro](docs/pomodoro.md); validate with `npm run test:pomodoro`.

### Ebook reader

Open **New tab → Ebook reader** to browse EPUBs in the vault, or open an `.epub` directly in Files. The library shows Continue reading, covers, titles, authors and progress. In the reader, chrome appears near the pane edges; side chevrons change chapters, clicking the outer thirds of the page or pressing arrow/Page keys turns pages, the bookmark button marks the page, and **Aa** holds reader settings, including emphasised word beginnings (bionic reading). Each book gets a folder of notes (`Book notes/<Book title>/` by default; Settings → Notes & templates → Books folder). Select text to highlight it: the first highlight creates the book's highlights note there, with comments added inline in the reader. Bookmarks go in the book's bookmarks note beside it and are listed under **Bookmarks** in the sidebar. See [EPUB architecture and scope](docs/epub-reader.md). Validate with `npm run test:epub`, `npm run test:epub-resize`, `npm run test:epub-taps`, `npm run test:epub-chapters`, `npm run test:epub-highlights`, `npm run test:epub-bookmarks` and `npm run test:epub-bionic` (isolated hidden test apps).
