# Architecture

This is a map for someone new to the code. The details live in the engineering manual ([native/README.md](native/README.md)) and in the feature docs that each section links.

## The shape of it

Notolibra is one macOS process. It is drawn by gpui, through gpui-kit 0.7.3 with the *GPUI Fast* renderer, which Notolibra vendors with patches in `native/vendor/`. The process opens a **vault**: a plain folder of Markdown, compatible with Obsidian. Everything the user makes is a file in that folder. App state that isn't the user's (layouts, browser profile, caches) lives in `~/Library/Application Support/Notolibra`.

Inside the window is a **pane workspace**: a tree of splits and tab groups, plus floating panes. Each tab shows an **applet**: notes, browser, PDF, EPUB, chat, Learn, code, terminal, drawing, artboard, library, feeds, organize (tasks, calendar), graph, piano, sheet music. Applets never talk to each other or to the workspace directly. Each one gets a `WorkspaceHost` from `app_core::host`, and the app crate implements that host.

```mermaid
flowchart LR
  subgraph Disk
    V[(Vault: Markdown files)]
    S[(Support folder:<br/>layouts, SQLite, profile)]
  end
  subgraph Process["notolibra-native (one process, gpui main thread)"]
    VI[vault_index<br/>FSEvents + SQLite cache]
    FT[text_crdt::FileText<br/>disk replica + draft replica]
    APP[crates/app<br/>pane workspace, launcher, menus]
    HOST[app_core::host<br/>WorkspaceHost]
    subgraph Applets
      NE[note_editor]
      BR[applet_browser]
      CH[applet_chat + Learn]
      OT[pdf · epub · code · terminal · drawing · …]
    end
    RT[chat_runtime<br/>CLI drivers + app tools]
  end
  ENG[[NotolibraEngine.framework<br/>Chromium 156, dlopen]]
  CLI[[claude / codex / opencode CLIs]]

  V <-- watch / read --> VI
  V <-- save / merge --> FT
  VI --> HOST
  APP --> HOST
  HOST --> Applets
  NE <--> FT
  OT <--> FT
  BR <-- engine_sys C API<br/>IOSurface frames --> ENG
  CH --> RT
  RT <-- stream-json / JSON-RPC / HTTP + MCP --> CLI
  RT -- tool calls --> HOST
  APP --> S
```

## Module map

The Cargo workspace is `native/`, with 64 crates. Rule of thumb: crates with an `applet_` or `app` prefix use gpui, and most of the rest don't.

| Layer | Crates | What they hold |
|---|---|---|
| **App** | `app` (`notolibra-native`) | Composes everything: the pane workspace (`src/workspace/`), launcher, Settings, menus, the app tools' catalogue, and the verification runs (`src/checks/`, `*_check.rs`). |
| **Applets** | `applets/{browser, chat, pdf, epub, code, terminal, drawing, artboard, files, graph, feeds, organize, piano, score}` | One crate per applet. They depend on `app_core`, `note_editor`, model crates and (without cycles) on each other, but never on `app`. |
| **Foundation** | `app_core`, `ui`, `note_editor` | `app_core`: theme, icons, keymap and Vim, the host interface, the vault index handle, agent-tool protocol. `ui`: the design system (tokens, components, gallery). `note_editor`: the Markdown editor and renderer. |
| **Text** | `text_crdt`, `editor_core`, `markdown`, `live_preview`, `note_model`, `math`, `diagrams`, `code_*` | The CRDT under every editor, the editor's buffer/selection/undo model, a Rust port of `@lezer/markdown`, live-preview rules as data, note logic (links, mentions, tags, suggestions), syntax highlighting and LSP. |
| **Vault** | `vault_index`, `vault_ops`, `vault_embed`, `embed`, `library`, `organize`, `feeds` | Index and watcher, file operations with link rewriting and undo, embeddings (llama.cpp), tasks and calendar models. |
| **Chat** | `chat_model`, `chat_store`, `chat_runtime`, `tool_protocol`, `learn`, `packs/*` | Timeline model, on-disk store, CLI drivers (Claude Code, Codex, OpenCode), the app tools' wire protocol, Learn's course model and its language packs. |
| **Browser** | `engine_sys`, `browser_data`, `web_note` | The engine's C API (loaded at run time), history/bookmarks/import (SQLite, Firefox formats), turning a page into a note. |
| **Media** | `pdf` (in its applet), `epub`, `epub_engine`, `canvas_core`, `drawing`, `artboard`, `image_cache`, `tts`, `piano`, `score`, `score_editor`, `scene3d` | Readers, canvases, the shared texture cache, on-device speech, music. |
| **Packaging** | `bundle` | `cargo run -p bundle` makes the `.app`, copies in the engine, language servers and Verovio, and signs it with a stable local identity. |

## Data flow, three paths worth knowing

**1. A keystroke in a note.** gpui delivers the key to `note_editor`. If Vim mode is on, it goes through Vim first. The editor applies an `editor_core` transaction, which becomes ops on the file's **draft replica** (`text_crdt::FileText`). `markdown` re-parses incrementally, and `live_preview` decides what renders. Both are built at `opt-level = 3` even in debug builds; `native/Cargo.toml` explains why. Autosave writes the draft. When the file changes on disk (the agent, another app, `git`), `vault_index` sees the FSEvent. The new text becomes ops on the **disk replica**, and the draft merges them, keeping unsaved edits. Undo flips a step's own ops. See [docs/note-merging.md](docs/note-merging.md).

**2. A web page.** `applet_browser`'s pane asks `browser_engine` (one small interface: `Page`, `PageState`, `PageRequestKind`) for a page. `engine_notolibra` implements that interface over `engine_sys`, which `dlopen`s `NotolibraEngine.framework`. Chromium's UI thread *is* gpui's main thread: the engine attaches to the running `NSApplication` loop, with no second message pump. The compositor's output `IOSurface` is handed over and shown as a layer under gpui's overlays, without a copy (`osr.rs`). Engine callbacks only write `PageState`, and the pane polls it every 4 ms, so no lock is held across an engine call. If the framework isn't there, `browser_engine::unavailable()` says why and the pane shows that instead. See [native/README.md → Browser engine](native/README.md#browser-engine) and the engine repository.

**3. A chat turn.** `applet_chat` hands the user's message, with its attached context (notes, a page's text, a screenshot), to `chat_runtime::service`. The provider driver speaks the CLI's own protocol:
- Claude Code: stream-json plus its control protocol, with the MCP server in the same channel.
- Codex: `codex app-server` JSON-RPC.
- OpenCode: a shared `opencode serve`, with the app tools as an MCP server on `127.0.0.1/mcp/<random token>`.

Tool calls come back to the main thread through `ToolHost` and run against the workspace (open a pane, read a PDF page, edit a note). Their edits go through the same CRDT path as typing. Transcripts are stored by `chat_store` in the support folder. See [docs/native-chat.md](docs/native-chat.md), decisions D1–D14.

## Key decisions

| Decision | Why | Where |
|---|---|---|
| Native Rust + gpui instead of Electron | Input latency and memory with a browser, PDFs and many panes open; the Electron app hit limits. The Electron code was not ported mechanically; its behaviours were re-specified. | [docs/cross-platform-core.md](docs/cross-platform-core.md) |
| Own Chromium embedding instead of CEF or WKWebView | Zero-copy frames under gpui overlays, run-loop attach, request filtering and document-start scripts in-engine. CEF's off-screen path copied frames and needed its own pump. | [docs/research/browser-engine/plan.md](docs/research/browser-engine/plan.md), engine repo |
| Engine loaded with `dlopen`, not linked | The app builds and runs without a 100 GB Chromium build. The engine can ship as a download. | `native/crates/engine_sys` |
| CRDT for every text, even single-user | The agent is a second writer. Merge beats conflict dialogs. | [docs/note-merging.md](docs/note-merging.md) |
| Drive the vendors' CLIs, don't call model APIs | No API keys in the app. Users keep their own subscriptions and agent features (tools, skills, sessions). | [docs/native-chat.md](docs/native-chat.md) D1–D3 |
| Applet crates behind a host interface | Incremental builds: a one-line edit in the app crate went from 9 s to 6.5 s. It also enforces boundaries. | [native/README.md → Crates](native/README.md#crates) |
| Plain Markdown vault, Obsidian-compatible | The user's notes outlive the app. | [docs/product-design.md](docs/product-design.md) |
| Verification runs inside the shipping binary | They drive the real workspace and engine in a hidden window. The trade-off: about 50k lines in `crates/app`; moving them behind a `checks` feature is planned. | [native/README.md → Background verification](native/README.md#background-verification) |

## Where to start reading

1. [`native/crates/app/src/main.rs`](native/crates/app/src/main.rs): startup order (support folder, engine, vault, workspace).
2. [`native/crates/app_core/src/host.rs`](native/crates/app_core/src/host.rs): what an applet can ask of the workspace.
3. [`native/crates/text_crdt/src/lib.rs`](native/crates/text_crdt/src/lib.rs): the merge model.
4. [`native/crates/applets/browser/src/browser_engine.rs`](native/crates/applets/browser/src/browser_engine.rs): the engine interface.
5. [`native/crates/chat_runtime/src/lib.rs`](native/crates/chat_runtime/src/lib.rs): the agent drivers.
