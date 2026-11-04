# Cross-platform core and downloadable applets — proposal

**Status: proposed October 17, 2026; not confirmed.** Macklin's answers to the first open questions are recorded under [Decisions](#decisions-october-17-2026). Nothing here changes the current Electron app or the specification until Macklin confirms it. If confirmed, it supersedes "Desktop comes first as an Electron application" in [product-design.md §8](product-design.md#8-ai-and-desktop-foundation) and answers part of engineering questions 5 and 7 in [§13](product-design.md#13-engineering-questions-before-implementation).

## What was asked

This came out of the [Dia teardown](research/teardowns/dia/README.md) discussion on October 17, 2026. Macklin's goals, in order:

1. **A core that is not tied to macOS.** "Whatever core we use should not be tied just to MacOS; it needs to be designed platform agnostic."
2. **A consistent interface on every platform.** He doesn't want the interface to depend on each OS's web view: "we want a consistent interface no matter the platform". If parts must be maintained separately per OS, the architecture should make that as easy as possible.
3. **A small core.** The core is the Markdown editor. Each applet becomes a downloadable extension, "that way we hopefully don't have to ship all these big files together with the note editor core".
4. **A full Chromium browser as one of those applets,** "a full browser experience with extensions and everything else", Chromium-based.

He ruled out Flutter.

Goals 2 and 3 together rule out an interface drawn by a web engine: either the core ships Chromium (Electron, today) or each OS draws it differently (Tauri and other system web views). Swift is ruled out as the core because SwiftUI and AppKit exist only on Apple platforms. Dia's own Windows port keeps the Swift logic but writes a separate Windows interface. So the interface has to be drawn by our own code.

## Decisions (October 17, 2026)

Macklin answered the first four open questions:

1. **Android may have its own interface.** "That's fine": Android shares the Rust core, and its interface is written natively. Consistency is guaranteed on desktop.
2. **Browser tabs live in the workspace panes.** They "must be same panes", like any other tab, from the first browser release. Separate browser windows (option A below) are not acceptable.
3. **A CEF patch or our own Chromium build is acceptable,** "whichever is best long-term". With extensions, research pointed to our own build; decision 5 then dropped extensions for the prototype. See [the direction below](#direction-stock-cef-in-alloy-style-own-chromium-later).
4. **Applets don't rely on Chromium.** Every applet is built on the Rust and gpui core. Math, Mermaid diagrams, PDF and Feeds get custom implementations. The browser component exists only for the browser applet. Studying PDF Expert, decompiled for ideas under the [teardown ground rules](research/teardowns/README.md#ground-rules), is a later possibility.

5. **The prototype drops Chrome extensions.** Decided after the [browser research](research/browser-engine/README.md): "lets make drop extensions the direction for prototype then in future we could expand into building our own chromium". The browser uses stock CEF in Alloy style. Our own Chromium build, which is what extensions would need, is a later expansion. This narrows goal 4 for now; it doesn't abandon it.
6. **Ad blocking is built in and on by default; that is enough for now.** Macklin: "lets add adblock (ublock origin) by default then be fine with that or brave's approach is fine too". The browser uses Brave's approach, a native engine (see [Ad blocking](#ad-blocking-built-in-on-by-default)). Running uBlock Origin itself would depend on CEF's unsupported extension path.

7. **Two kinds of applet: core applets now, third-party extensions later.** Macklin: "there should be core applets, like browser, but I was thinking in future we could support extensions similar to how obsidian does it". See [Core applets and extensions](#core-applets-and-extensions).
8. **Extensions are sandboxed.** Macklin: "lets have them sandboxed". They are chosen over Obsidian-style full access. An extension:
   - runs isolated, reaching the vault, network and other capabilities only through the core;
   - draws only with the fixed set of gpui components;
   - declares its permissions, which are shown when it is installed.

This document applies decision 4 to the Ebook reader as well, and to every other applet: none of them loads the browser component.

## Recommendation

- **Interface:** gpui, the GPU-drawn Rust UI framework Zed is built on.
- **Core:** Rust (vault, Markdown, index, sync, applet host).
- **Agent runtime:** the existing TypeScript (T3 Code's provider and Effect architecture), kept as a sidecar process.
- **Browser:** a downloadable Chromium component behind a narrow API of our own. Since October 18, 2026 that is our own Chromium build, NotolibraEngine, without extensions (decision 5); stock CEF in Alloy style came first and is removed.

```
Applets             shared; downloadable; written against a versioned applet API
App core            shared Rust: vault, Markdown, index, drafts/review, sync, applet host
Interface           shared: drawn by gpui, identical on every OS
──────────────────────────────── platform boundary ────────────────────────────────
Platform layer      one small implementation per OS (most of it is gpui's own)
Sidecars            agent runtime (TypeScript, Bun-compiled); language servers; pty
Browser component   downloaded: our own Chromium (NotolibraEngine; CEF until October 18, 2026); behind our API
```

### Why gpui

| Toolkit | Language | For | Against |
| --- | --- | --- | --- |
| **gpui** | Rust | Built for an editor: text layout, selection, multi-cursor and IME are proven in Zed on macOS, Windows and Linux. Apache-2.0. Fast: Zed's own priority, and ours (§ "Highest usability priority"). | Pre-1.0, with breaking changes as Zed evolves; sparse docs |
| Iced | Rust | Stable, MIT licence; System76's COSMIC desktop uses it | Text editing and IME weaker; a poorer fit for a rich Markdown editor |
| Qt Quick (QML) | C++ | The most mature self-drawn toolkit; strong text, IME and accessibility | C++; static linking needs a commercial licence |
| Avalonia | C# | Mature, Skia-drawn, rich controls | Moves the product to .NET |
| Flutter | Dart | Mature desktop support; AppFlowy proves it for notes | Ruled out by Macklin |

gpui already has the structure this proposal asks for. Zed's repository splits it into `gpui` plus one backend crate per platform: `gpui_macos`, `gpui_windows`, `gpui_linux`, the shared `gpui_wgpu` renderer, and experimental `gpui_ios` and `gpui_web`. `gpui_platform` picks the backend for the host OS.

**Licensing.** gpui's crates are Apache-2.0, which is compatible with the proprietary product. Zed's application crates are not. `editor`, `terminal`, `workspace` and `markdown_preview` are GPL-3.0-or-later, so they are behaviour references only; their code must not be copied (see AGENTS.md on source reuse). Longbridge's `gpui-component` (Apache-2.0) adds standard controls, a code editor with Tree-sitter, and Markdown rendering. It is a candidate for the role `src/components/ui` plays today.

**Churn.** Apps build against gpui as a Git dependency on Zed's repository. crates.io's `gpui` 0.2.2 is from October 2025, and community forks such as `gpui-box` and `open-gpui` republish it. We would:
- pin one Zed revision and upgrade deliberately;
- keep our own thin component layer between gpui and the applets, so an upstream change touches that layer rather than every applet.

## Rules that keep per-OS maintenance small

1. **Only the platform layer may call OS APIs.** Everything above it depends on interfaces. Enforce this with crate boundaries: shared crates can't depend on platform crates.
2. **Every platform service has a fake.** This is Dia's Live/Noop client pattern. Shared layers are tested headless on any OS, which also keeps test windows hidden.
3. **One conformance suite per platform service,** run against each OS's implementation. A new OS is done when the suites pass.
4. **CI builds and tests macOS, Windows and Linux from the first commit,** even while only macOS ships. Portability decays the moment it isn't checked.
5. **The browser has its own narrow API.** Only the browser view host (placing Chromium in a pane) differs per OS.

Platform services and who provides them:

| Service | Provided by |
| --- | --- |
| Windows, GPU surface, keyboard, IME, mouse, clipboard, menus, cursors | gpui |
| Text shaping and fonts | gpui |
| Accessibility | gpui (to be checked per OS) |
| File dialogs, open-in-default-app, Trash | us (thin per-OS) |
| Secrets (keychain, Credential Manager, Secret Service) | us |
| Notifications, tray or menu bar, launch at login | us |
| Process spawning and agent sandbox (macOS `sandbox-exec`; others to be designed) | us |
| Updater, code signing, packaging | us, per OS |
| Browser view host | us, per OS |

## Applets

Each applet is a package with a manifest: id, version, required core API version, declared permissions, and any per-OS native parts. The core is the only authority, as in Dia, where the agent asks the Swift host for every model call, tool call and permission. Applets ask the core for vault reads and writes, network, processes and notifications, so review, drafts and approvals stay in one place. Native parts such as language servers and the pty run as sidecar processes the core spawns.

Packages are signed and fetched from our update channel. Downloaded native binaries must be code-signed and notarized on macOS and signed on Windows. The first-party applets use the same path as any future third-party ones.

What stays in the core is the Markdown editor and everything it needs every day: files, search, links and mentions, outline, settings, and the chat pane's interface.

### Core applets and extensions

Rust has no stable binary interface: code that draws with gpui must be built with the same compiler, gpui revision and core as the app that loads it. That separates two kinds of applet (decision 7).

**Core applets** are ours: Browser, PDF, Code, Terminal, Drawings and the rest of the table below.
- They are Rust crates in the core's workspace, built and released with each core version.
- "Downloadable" covers their heavy parts, which are data or separate processes and so have no binary-interface problem: CEF, language servers, the PDF rasterizer, fonts. The Rust code itself is small. Whether it ships inside the core binary or as a version-locked library downloaded on first use is a packaging choice.
- They are written against the same applet API extensions will get, as an internal Rust trait: commands, panes and views, vault access through the core, settings, events, and code-block renderers. The extension API is then a projection of something already in use, not a second system.

**Groundwork in the native app (November 3, 2026):** each core applet is a crate of its own (`native/crates/applets/`), written against an internal applet API in `app_core` (native/README.md → Crates): the host's interface to the workspace (`app_core::host`), note views an applet registers (`note_applet::register`), its tools for the chats (`agent_tools`), settings rows, and hooks for what one applet offers another (live web pages, site icons). The browser applet is a leaf only the app depends on, and the bundle can be packaged without NotolibraEngine (`cargo run -p bundle -- --no-engine`). Not yet: building the app without the browser crate, and loading an applet's code at run time.

**Extensions** are third-party, later, in the spirit of Obsidian's community plugins, and sandboxed (decision 8). Some of what Obsidian allows can't carry over here:
- Obsidian plugins are JavaScript running in its Electron window, with full access to the DOM, Node.js and CodeMirror, and no sandbox. Notolibra's core has no DOM (decision 4), and its core is the only authority over the vault, drafts and approvals.
- Extensions therefore run isolated and ask the core for capabilities they declare, the way applets do.
- They draw with a fixed set of gpui components (lists, forms, Markdown, buttons, canvases) rather than arbitrary HTML and CSS. This is Raycast's model: its TypeScript and React extensions render through native components.
- What extensions can most usefully do is register commands, code-block renderers (as Dataview, Mermaid and Charts plugins do), views, settings, vault and metadata queries, and editor decorations and completions.
- Existing Obsidian plugins won't run unchanged. The ones Macklin's vault relies on are core features in the specification already: unique notes, periodic notes, the calendar and Templater-style templates.

How today's applets would move:

| Applet | In the new core |
| --- | --- |
| Editor, Files, Search, Outline, Calendar, Tasks/Schedule, Pomodoro, Timer, Notifications, Vault graph (2D) | Native gpui; core or small downloads |
| Chat | Native interface; agent runtime in the TypeScript sidecar |
| Code | Native gpui editor (Zed shows the path); language servers (pyright and TypeScript, ~56 MB today) as downloads |
| Terminal | Native; Ghostty's libghostty-vt (MIT) as T3 Code uses it, with our own PTY (October 22, 2026; `alacritty_terminal`, which Zed builds on, until then) |
| PDF | Our own viewer, highlights and annotations. The page rasterizer is a library choice (see below). |
| Math, Mermaid diagrams | Our own implementations: TeX math layout and a Mermaid parser with graph layout, drawn by gpui |
| Feeds articles, Ebook reader | Article and chapter HTML converted into our own document model and laid out natively, in note typography. This is the approach Dia's libContentConversion takes for HTML to Markdown. Not a general HTML/CSS engine. |
| Drawings, Artboard, Library, Piano | Native gpui rewrites |
| Vault graph (3D), Pavilion | Custom wgpu rendering |

**PDF rasterizer options.** All three are separate libraries, not the browser:
- **PDFium:** Google's PDF engine, which Chromium also embeds, used through `pdfium-render` (MIT/Apache-2.0). Mature.
- **hayro:** a pure-Rust PDF rasterizer (0.8.0, Apache-2.0/MIT). Younger, but no C++ dependency.
- **MuPDF:** its Rust bindings are AGPL-3.0, so it is out unless a commercial licence is bought.

Compare fidelity and speed on the vault's own PDFs before choosing.

Today's 869 MB macOS build is not a guide to the new core's size. 286 MB of it is Electron's Chromium, and most of `app.asar`'s 495 MB is libraries Vite has already bundled, shipped again as raw `node_modules`. Dia's Swift application binary, with about 330 modules, is 127 MB. A gpui core should be well under that, but that is an estimate to measure in the prototype.

## The browser component

Requirements for the prototype direction (decision 5): Chromium pages in workspace panes; every browser UI surface drawn by gpui; downloaded on demand; the same API on every OS. **Chrome extensions are out for now**, and with them the Chrome Web Store. Dia's ArcCore is the model for the boundary:
- Chromium (331 MB) is one framework, with its helper apps inside it.
- It sits behind 205 Objective-C++ headers.
- Chromium's dialogs and permission prompts arrive as data for native UI to draw.

### Direction: stock CEF in Alloy style, own Chromium later

**Changed October 18, 2026:** our own Chromium build now, not later. Prebuilt CEF lacks H.264, AAC and HEVC, so Twitch and other H.264-only sites can't play, and enabling them means compiling Chromium anyway; Macklin chose to build our own Chromium directly, modelled on Dia's ArcCore, over a custom CEF build. See [the research's direction change](research/browser-engine/README.md#direction-changed-october-18-2026). The stock-CEF pane below stayed in the app until our build replaced it the same day ([phase 1 log](research/browser-engine/phase-1-log.md)).

The [research](research/browser-engine/README.md) compared CEF in Chrome style plus our own patch (option C) with our own Chromium build (option D). Extensions were what forced either of those. Without them, CEF's lighter **Alloy style** meets every remaining requirement unmodified ([cef.md](research/browser-engine/cef.md)):

- **Panes on every OS, no patch.** Alloy embeds in a native parent on macOS, Windows and Linux X11; the CEF maintainer calls it "fully supported (all platforms) with Alloy style". On macOS the page's view is added inside our own view, as Dia does.
- **No Chrome UI.** JavaScript dialogs, permission prompts, context menus, file dialogs, HTTP sign-in, certificate errors and downloads reach us through CEF handlers. In windowed mode, `<select>` dropdowns are still drawn natively by Chromium; with off-screen rendering they become ours too (`OnPopupShow`).
- **Off-screen rendering is available.** It is the upgrade path if layering ever needs it, and it also covers Wayland, where native embedding is unsupported.
- **No Chromium build.** We use CEF's prebuilt distributions (about 132 MB compressed on macOS arm64) through `cef-rs` (154.5.0, matching CEF 154.0.34). Upkeep is updating CEF and `cef-rs` every four to eight weeks, plus security releases, with no patches to rebase.

What Alloy style gives up besides extensions, all of it Chrome's browser layer:
- **Chrome's password manager and autofill.** Its password-manager page crashes in Alloy style, CEF issue #3763. Saving and filling passwords becomes our own feature, or is left to the user's password manager; that is an open question below.
- **Importing from other browsers.** Chrome's importer needs a Chrome `Browser` object, which Alloy doesn't have; import is ours. (Built October 18, 2026: one framework for every browser and kind of data, with Zen's and Firefox's bookmarks, history and open tabs first; [browser-data.md](browser-data.md).)
- **Chrome's settings, history, bookmarks and downloads pages.** These become Notolibra's own interface; history and bookmarks can be notes. (Settled October 18, 2026, in [browser-data.md](browser-data.md): bookmarks are notes, one per page, with a `url` property, in the vault's bookmarks folder; history stays in a SQLite store shared by every platform, `native/crates/browser_data`, which also keeps a derived copy of the bookmarks for ranking.)
- **Safe Browsing,** which would need a commercial arrangement in any case.

### Ad blocking: built in, on by default

Following Brave rather than running uBlock Origin as an extension:
- **Engine.** Brave's [`adblock-rust`](https://github.com/brave/adblock-rust) (MPL-2.0; usable as an unmodified dependency in a proprietary product, with changes to its own files shared). It reads uBlock Origin's filter syntax, including cosmetic filters, and uBlock Origin's scriptlet and redirect resources. Dia ships a native ad blocker too: its engine flags include one.
- **Network blocking.** Each request is checked in CEF's resource request handler (`OnBeforeResourceLoad`, cancel on a match). That is a supported Alloy-style API, so no extension machinery is involved.
- **Cosmetic filtering and scriptlets.** Element-hiding CSS and scriptlets for each page come from the engine and are injected by the browser component when the page loads.
- **Filter lists.** EasyList, EasyPrivacy and uBlock Origin's own lists are downloaded and updated at runtime, not bundled. uBlock Origin's lists and resources (`uBlockOrigin/uAssets`) are GPL-3.0, so we fetch rather than ship them. That needs a licensing check before release.
- **Controls.** On by default, with a per-site off switch and a blocked-request count, drawn by gpui like the rest of the browser interface.

Why not uBlock Origin itself:
- The full uBlock Origin is a Manifest V2 extension, which current Chrome no longer runs.
- uBlock Origin Lite (Manifest V3) would rely on extensions working in Alloy style, which CEF doesn't support (decision 5).
- A native engine also blocks before a request leaves the network stack, and needs no popup or toolbar.

**Later: our own Chromium build for extensions.** When extensions are wanted, the research's option D applies:
- Start from pristine Chromium, not ungoogled-chromium.
- Use a Brave-style patch layout and ride Extended Stable.
- Put our own `BrowserWindow` behind the same browser API.

Expect an estimated 20,000–35,000 lines and a quarter to half of a solo developer's time on upkeep; see the research for the full plan, its macOS prototype and why CEF's Chrome style was rejected. CEF's code is BSD-3, so its Alloy hosting and off-screen view remain references for that build.

**The boundary is what makes the later switch cheap.** The core and the browser applet never see CEF or Chromium types. They talk to our own narrow browser API: tabs, navigation, a pane host view, and dialogs, prompts and menus delivered as data, as with ArcCore's `ArcWebContentsUIDelegate`. Design that API so extension surfaces can be added later: action list, popups, install prompt. A Chromium-based engine then replaces CEF behind it without touching the core or the browser applet's interface.

**Airspace.** Stock gpui draws each window into one `CAMetalLayer`, so an embedded browser view would cover gpui's menus, palette, drag previews and floating timer in its rectangle.

**GPUI Fast solves this, and the prototype uses it** (confirmed October 17, 2026). [GPUI Fast](https://github.com/longbridge/gpui-fast) (Apache-2.0, selected through gpui-kit's `gpui-fast` feature) ports Zed pull request #62379. A window can present its scene on several ordered surfaces, with platform-native views between gpui's base content and its overlays:
- macOS: layers;
- Windows: DirectComposition visuals;
- Wayland: subsurfaces;
- X11: child windows.

The browser pane parents CEF's view into such a native surface, so gpui dialogs, menus and popovers draw over the page with no pop-up windows. A page `alert()` drawn as a gpui dialog over the page confirms it.

This replaces the earlier plan of pop-up windows for floating UI, which followed Dia's split. What remains of that plan:
- **Snapshots while anything moves,** if resizing shows the page lagging its pane, as Dia's `PaneTransitionSnapshotView` suggests. Not yet measured.
- **Compositing pages into gpui's own scene** (CEF off-screen rendering, which GPUI Fast's `ExternalGpu` surfaces could host) stays a later option.

**Release cadence.** Chrome releases every two weeks (since Chrome 153, September 8, 2026); CEF cuts a branch about every four weeks, with Extended branches about every eight. A downloadable browser still needs an automated pipeline that ships CEF security updates about weekly.

**Google's terms.**
- Sync is closed to Chromium derivatives (since March 15, 2021), so sync is ours.
- Safe Browsing's free API is non-commercial; the commercial service is Web Risk.
- Widevine needs a licence agreement. Whether protected video works in Alloy style is a prototype check.
- When extensions return: the Chrome Web Store's terms (§4.4.2) permit access only through Google's interface. Installs would go through the real store page in a tab, which needs a legal check before release.

## Agent runtime

[§8](product-design.md#8-ai-and-desktop-foundation) chose T3 Code's provider and Effect architecture in TypeScript. That doesn't have to change. Dia runs its agent runtime the same way: a Bun-compiled sidecar that holds no authority and asks the native host over a unix socket for every model call, tool call and permission ([agent-server.md](research/teardowns/dia/agent-server.md)). Notolibra's `electron/codex/*` and `electron/chat-service.ts` would move into such a sidecar.

The Rust core keeps authority over the vault, drafts and approvals, and serves the sidecar's tool and file requests. The protocol is typed and versioned, and the existing fake Codex (`archive/electron/scripts/fake-codex.mjs`) tests it.

## Android

gpui has no Android backend: Zed's repository has `gpui_ios` and `gpui_web`, but nothing for Android. [§9](product-design.md#9-android-personal-sync-and-attachment-availability) makes Android the first mobile platform. Under this proposal, the Rust core (vault, Markdown, sync, CRDT) would be shared with Android through UniFFI bindings, and the Android interface written natively, for example in Jetpack Compose. The desktop interface is consistent everywhere, and Android's is separate. Macklin accepted this (decision 1). Keeping the core free of desktop assumptions matters for this: no gpui types below the interface layer.

## Migration

The current Electron app keeps shipping. The new core grows alongside it, and an applet moves only when its native version reaches parity with its current behaviour and tests. What carries over:
- every product decision and acceptance scenario in the specification;
- the agent runtime (as the sidecar);
- the test scenarios, re-expressed against the new core.

What is rewritten: the interface (`src/`), and the vault, knowledge and file services (`electron/*.ts` other than chat and Codex), which move to Rust for responsiveness.

## Prototype plan

Each step has a pass condition. The prototype lives in its own directory and does not touch the Electron app.

1. **Shell.** A gpui app with tabs and splits and a native Markdown pane that opens a vault folder, edits with live-preview headings, emphasis and links, and saves.
   - Pass: on a 10,001-note vault, input-to-next-frame p95 under 33 ms with no input event over 50 ms (the current regression ceilings), and macOS, Windows and Linux CI building and running the headless tests.
2. **Agent sidecar.** The chat code compiled with Bun as a sidecar, connected over a socket.
   - Pass: one complete turn, with streaming, a tool call and an approval, against the fake Codex, driven from a gpui chat pane.
3. **Browser component.** Download a prebuilt CEF distribution after launch, load it from that directory with `cef-rs` (`framework_dir_path` plus its helper apps on macOS), and put it behind a first cut of our browser API. On macOS, check that:
   - gpui and CEF share one `NSApplication`: gpui's `GPUIApplication` gains CEF's `CefAppProtocol` methods, and gpui's run loop drives `CefDoMessageLoopWork`;
   - an Alloy-style browser's view sits inside a gpui pane and moves between panes;
   - a JavaScript dialog, a permission prompt, a context menu and a file dialog are drawn by gpui through CEF's handlers;
   - a gpui menu opens as a pop-up window over the browser pane, and a snapshot stands in for the page while a pane resizes;
   - ad blocking works: `adblock-rust` with EasyList and uBlock Origin's lists blocks requests on a test page through `OnBeforeResourceLoad`, cosmetic filters hide elements, and page load time is measured with blocking on and off;
   - spot checks are recorded: H.264 video, Widevine-protected video, spellcheck, and `target=_blank`/`window.open` handled through `OnBeforePopup`.
   - Pass: the first five, plus the spot-check results. Then repeat the embedding check on Windows and Linux X11.
4. **Applet package.** One small applet (Timer) built as a signed package: downloaded, verified, loaded, asking the core for its notification permission.
   - Pass: install, update and removal without restarting the core.

## Prototype status (October 17, 2026)

Macklin asked to start the prototype. It is in [`native/`](../native/README.md), separate from the Electron app.

**Revisions used** (recorded per AGENTS.md):
- gpui-kit 0.7.3, which pins the `gpui-pre` 0.3.9 snapshot of Zed at `93d745668805029476e6d7fbb19652116fed51de`, with GPUI Fast 0.1.9 selected;
- `cef` 154.5.0+154.0.34, i.e. CEF 154.0.34 and Chromium 154.0.8037.98;
- Rust 1.98.1.

**Working, checked by an off-screen run on macOS:**
- CEF starts inside gpui's process. gpui's `GPUIApplication` gains the three Chromium protocol methods at startup, and CEF's external message pump runs from gpui's main thread.
- An Alloy-style browser is parented into a GPUI Fast native surface inside a pane, and loads and renders a page.
- Page dialogs arrive through CEF's handler and are drawn as gpui dialogs over the page.
- Beside the browser: a Markdown note list and editor that opens and saves files.

Against step 3's checks:

| Check | Result |
| --- | --- |
| Shared `NSApplication` | Passed |
| Page inside a pane | Passed |
| JS dialog drawn by gpui | Passed |
| gpui overlay over the page | Passed, through composition rather than pop-up windows |
| Moving a page between panes | Not tested |
| Context menu, file dialog, snapshot on resize, spot checks (H.264, Widevine, spellcheck, popups) | Not yet |
| Ad blocking | Passed:<br>• network blocking, element hiding, the blocked count and the per-site switch (`NOTOLIBRA_ADBLOCK_TEST`);<br>• uBlock Origin's redirect files and scriptlets, run in the renderer before page scripts;<br>• YouTube: no ad slots or ads, and normal playback (`NOTOLIBRA_YOUTUBE_TEST`).<br>Not yet: procedural filters and the load-time comparison. |

**GPUI Fast input bug, patched locally (October 17, 2026).** A press that begins on gpui content loses its drag and release events once the pointer is over a composited native view; GPUI Fast hands them to the native view. So a pane divider dragged across the browser page stopped moving. The prototype vendors `gpui-fast-macos` 0.1.9 with a fix that keeps such presses with gpui (`native/vendor/README.md`), and a scripted divider drag checks it. Not yet reported upstream.

**Pane resizing matches Dia and Helium (October 17, 2026).** When a browser pane is resized, the page reflows about one frame after the pane edge moves, a slight horizontal wiggle. Macklin compared it with Dia and Helium and found the same behaviour in both, so it comes from Chromium's resizing rather than from this embedding. Chrome avoids it in its own windows with `ui::CATransactionCoordinator`, which waits for the page's new frame together with its GPU process; CEF doesn't expose that. Workarounds tried and dropped:
- **Holding the page's size during a drag** left the grown area blank.
- **Overscanning the page** made it reflow when a drag started and ended.
- **Waiting for the frame inside layout** caused rubber banding: CEF's pump delivers input re-entrantly.

Off-screen rendering composited by gpui remains the route if this ever needs to beat Chromium browsers.

**Off-screen rendering, implemented (October 17, 2026).** Macklin asked for it because tab previews, tab overviews, pane animations and pages inside Notolibra's own views all need page pixels. The browser pane now renders off screen on macOS (`native/README.md`):
- Chromium's shared `IOSurface` frames are copied into our own surfaces and shown in a view inside a GPUI Fast composition surface.
- Pointer input arrives through `WindowComposition::on_input`; keys come from AppKit's current event while the page has gpui focus; cursors and `<select>` dropdowns are handled.
- Off-screen checks pass for page load and render, a gpui dialog over the page, clicking a field and typing into it, the divider drag, and the scrollbar.
- Scrolling (after Macklin found it uneven and saw the scrollbar thumb drop its drag outside the strip):
  - pages render at the display's refresh rate rather than 60 fps;
  - Chromium's smooth-scroll animation is off, since off-screen wheel events lose the trackpad's precise marking;
  - the CEF pump runs every 4 ms;
  - the thumb drag follows the pointer anywhere until release.

  Whether trackpad scrolling now feels smooth needs Macklin's own check on real hardware.

Not yet done for off-screen pages: IME, drag and drop, screen readers, a Metal copy, and a gpui context menu. These are the costs listed when it was proposed.

Steps 1 (live preview and latency), 2 (agent sidecar) and 4 (applet packages) have not started, nor have Windows and Linux builds.

## Open questions

The first four were answered on October 17, 2026; decisions 5 and 6 followed the browser research (see [Decisions](#decisions-october-17-2026)). Still open:

1. Confirm the whole proposal, which replaces §8's Electron decision. Prototype work has begun at Macklin's request; the Electron app remains the product until this is confirmed.
2. Is the Ebook reader's fidelity acceptable under the document-model approach? Books lose CSS that the converter doesn't support, which is the trade for not relying on Chromium.
3. Which PDF rasterizer: PDFium or hayro? To be decided by a comparison, after any PDF Expert study.
4. Passwords and autofill in the browser, without Chrome's password manager: build our own saving and filling, or leave it to the user's password manager?
5. The extension runtime, when extensions come:
   - **TypeScript in an embedded JavaScript engine:** QuickJS, already in the prototype for uBlock Origin's scriptlets. One engine per extension in an extension-host process, with no I/O except what the core grants. It's light, it is sandboxed by construction and it runs on Android, but it has no JIT.
   - **WebAssembly components** (wasmtime with WIT interfaces, as Zed does): a stronger sandbox and any source language, but JavaScript is heavier inside it.
   - **A Bun or Deno extension-host process,** like VS Code's: the fastest to build, but the sandbox depends on Deno's permissions or on review.

   Any of the three must hold the sandbox (decision 8): no capability except what the core grants, and limits on memory and run time. The applet API and the gpui component set decide more than the runtime does, and they come first.

## Sources and revisions checked

- Zed `main` at `56934ec0560bce8929025497411de7f5322fb6ca` (October 17, 2026): crate list, gpui and platform crate licences, application crate licences.
- crates.io: `gpui` 0.2.2 (October 22, 2025), `cef` 154.5.0+154.0.34 (October 7, 2026), `alacritty_terminal` 0.26.0, `pdfium-render` 0.9.4, `hayro` 0.8.0 (October 4, 2026), `mupdf` 0.8.0 (AGPL-3.0).
- [longbridge/gpui-component](https://github.com/longbridge/gpui-component): `LICENSE-APACHE`.
- [brave/adblock-rust](https://github.com/brave/adblock-rust) (MPL-2.0) and [uBlockOrigin/uAssets](https://github.com/uBlockOrigin/uAssets) (GPL-3.0), licences checked October 17, 2026.
- [tauri-apps/cef-rs](https://github.com/tauri-apps/cef-rs); [CEF M125 announcement](https://groups.google.com/g/cef-announce/c/s1WaovAopFo/m/LV5eiNX1BgAJ); [CEF issue #3294](https://github.com/chromiumembedded/cef/issues/3294).
- Sizes measured October 17, 2026:
  - `release/mac-arm64/Second Brain.app`: 869 MB in all, with `Frameworks` 286 MB, `app.asar` 495 MB and `app.asar.unpacked` 86 MB.
  - `/Applications/Dia.app` 1.53.0: 1.3 GB in all, with `MacOS` 127 MB and `ArcCore.framework` 331 MB.
- The [Dia teardown](research/teardowns/dia/README.md): the ArcCore API, the agent sidecar and the host-authority pattern.
