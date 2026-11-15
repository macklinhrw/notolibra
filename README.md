# Notolibra

**Notes, the web, PDFs, ebooks and AI chat, all over one folder of Markdown, in one native macOS app.**

<p align="center">
  <img src="docs/media/notolibra-hero.gif" alt="Notolibra: a note, a PDF and a chat about both, side by side" width="900">
</p>

Notolibra is a workspace where a person and an AI agent work on the same notes. Every tool is an *applet*: a Markdown editor with live preview and Vim mode, a Chromium browser, PDF and EPUB readers, a chat that drives Claude Code, Codex or OpenCode, a code editor with LSP, a terminal, a drawing canvas, an artboard, feeds, tasks and calendar, and a Learn applet for courses and spaced repetition. Each applet is a tab you can split and rearrange. They all read and write the same folder of plain Markdown (an Obsidian vault works as is). The agent in the chat can operate every applet, so it can read the PDF you have open, save a web page as a note, or edit the note you're typing in. Your unsaved edits merge with its changes instead of conflicting.

It is written in Rust and drawn with [gpui](https://github.com/zed-industries/zed/tree/main/crates/gpui), the UI framework behind Zed. It replaced an earlier Electron version of the same app.

*Above: attach a screenshot, a note or a page, and chat with Claude Code, Codex or OpenCode beside your work.*

| | |
|---|---|
| ![A note, a PDF and the web, side by side](docs/media/notolibra-note-pdf.webp) | ![Highlights become notes](docs/media/notolibra-highlights.gif) |
| **Every tool is an applet.** About 35 of them, each a tab you can split and rearrange: here a note, a PDF and a browser tab. Vim mode works in every editor, and ⌘K searches pages and blocks. | **Highlights become notes.** Highlights in books and PDFs go into a note for that book, each linked back to its passage. |

## The interesting parts

- **Its own embedded Chromium.** The browser pane runs *NotolibraEngine*, a Chromium 156 build on `//content` with a small C API ([`ne_engine.h`](native/crates/engine_sys/include/ne_engine.h)). It lives in a companion repository, [notolibra-engine](https://github.com/macklinhrw/notolibra-engine). Chromium's UI thread is attached to the AppKit run loop gpui already runs, so there is no second message pump. Each page frame arrives as an `IOSurface` and is shown with no copy, inside a native layer that sits *between* gpui's content and its overlays, so gpui menus, dialogs and popovers draw over live web pages. Dialogs, `<select>` lists, context menus and permission prompts come from the engine as data and are drawn by gpui. Ad blocking (Brave's adblock-rust with uBlock Origin's lists and scriptlets) and Dark Reader run inside the engine's request filter and its document-start scripts. App side: [`browser_engine.rs`](native/crates/applets/browser/src/browser_engine.rs), [`engine_notolibra.rs`](native/crates/applets/browser/src/engine_notolibra.rs), [`osr.rs`](native/crates/applets/browser/src/osr.rs).
- **A CRDT under every editor, so the agent and you can't conflict.** Every editable document (notes, code, drawings) is an operation-based sequence CRDT with a disk replica and a draft replica ([`text_crdt`](native/crates/text_crdt/src/lib.rs)). If the agent, another app or `git pull` changes a file while you have unsaved edits, the two merge. Structured notes (drawings, boards) merge by record and field. Undo flips the ops of a step rather than writing new ones, so it stays correct after a merge.
- **Agents drive the app through the CLIs' own protocols.** Chat runs the `claude`, `codex` and `opencode` CLIs through their native protocols: stream-json with its control channel, `codex app-server` JSON-RPC, and OpenCode's HTTP API and event stream. It does this with no async runtime ([`chat_runtime`](native/crates/chat_runtime/src/lib.rs)). The app's tools (open a pane, read the page, edit a note, answer from a PDF) are served to each session as an MCP server, either in-channel or over a per-chat authenticated localhost endpoint ([`mcp_http.rs`](native/crates/chat_runtime/src/mcp_http.rs)). The app needs no API keys; each CLI keeps its own login.
- **Measured, not guessed.** The app has a built-in verification harness. Hidden-window runs drive the real workspace (typing, pane drags, page loads, hover) and assert on pixels, frame timings and state. The per-keystroke editor path builds at `opt-level = 3` even in debug builds, and the reasons are written down with numbers in [`native/Cargo.toml`](native/Cargo.toml). A build-time ratchet ([`build.rs`](native/crates/app/build.rs)) fails the build when hand-styled UI creeps back in.

Also: a Rust port of `@lezer/markdown` ([`markdown`](native/crates/markdown)); on-device embeddings for search by meaning (llama.cpp, EmbeddingGemma); on-device text-to-speech; Jupyter notebooks; a vault index that watches the folder through FSEvents and caches it in SQLite.

## Architecture in brief

```
native/
  crates/app            notolibra-native: the pane workspace, launcher, settings, menus, verification runs
  crates/applets/*      one crate per applet (browser, chat+learn, pdf, epub, code, terminal, drawing, …)
  crates/app_core       what every applet shares: theme, keymap + Vim, vault index, the host interface
  crates/note_editor    the Markdown editor and live preview
  crates/*              gpui-free models and engines: text_crdt, markdown, vault_index, chat_runtime, embed, tts, …
  crates/engine_sys     bindings to NotolibraEngine's C API, loaded with dlopen at run time
  vendor/               patched gpui-fast, gpui-component, parley, blitz-dom; prebuilt llama.cpp and libghostty-vt
```

Applets depend on `app_core` and on model crates, never on the app crate. Whatever an applet needs from the workspace goes through `app_core::host`. About 45 of the 64 workspace crates have no gpui dependency, and their tests run on their own. See [ARCHITECTURE.md](ARCHITECTURE.md) for the module map, the data flow and the key decisions.

## How it's built

Notolibra is a solo project built with AI coding agents (Claude Code and Codex, through [T3 Code](https://github.com/pingdotgg/t3code)). I set the product direction, write the specifications in [`docs/`](docs/), review the changes and decide what ships. The agents write most of the code against those specs. The repository is set up for that way of working:
- [AGENTS.md](AGENTS.md) holds the standing rules.
- Each feature doc records its decisions with dates and measurements.
- The verification runs let an agent prove a UI change on the real app instead of claiming it works.

## Getting started

Requirements:
- An Apple Silicon Mac. It is developed on macOS 26; the app bundle declares macOS 13 as its minimum.
- Xcode, for the Metal shader compiler. On Xcode 26, also run `xcodebuild -downloadComponent MetalToolchain`.
- [rustup](https://rustup.rs). The pinned toolchain (Rust 1.98.1) installs itself on first build.
- Optional: Node 20+, which bundles the Code applet's TypeScript and Pyright language servers.
- Optional: the `claude`, `codex` or `opencode` CLI on your `PATH`, for Chat.

```sh
git clone https://github.com/macklinhrw/notolibra
cd notolibra/native
cargo build
cargo run -p bundle -- --no-engine     # packages bundle/notolibra-native.app, signed with a local identity
open bundle/notolibra-native.app
```

It opens a demo vault. To open your own folder of Markdown, use **File → Open vault…**, or set `NOTOLIBRA_VAULT=/path/to/notes`.

**The browser engine.** Without NotolibraEngine everything works except web pages: browser panes say the engine isn't installed and why. No prebuilt engine is published yet. To build one you need a Chromium checkout and build, about 100 GB and a few hours; then `cargo run -p bundle` (without `--no-engine`) packages it into the app. See [docs/engine.md](docs/engine.md).

**Tests.** `cargo test -p text_crdt -p markdown -p vault_index …` runs the gpui-free crates' tests; CI runs the full list and `cargo fmt --check` ([.github/workflows/ci.yml](.github/workflows/ci.yml)). The verification runs that drive the whole app in a hidden window (`NOTOLIBRA_*_TEST`) are described in [native/README.md](native/README.md#background-verification).

## Status

I use it every day, and it's under active development. It's macOS-only for now. The app layer is written so that a second platform needs a new shell, not a rewrite ([docs/cross-platform-core.md](docs/cross-platform-core.md)). Expect rough edges. The detailed engineering manual is [native/README.md](native/README.md), and the product specification is [docs/product-design.md](docs/product-design.md).

## License

Notolibra is free software under the [GNU General Public License v3.0 or later](LICENSE). Bundled third-party code, fonts and data keep their own licenses. See [THIRD_PARTY_NOTICES.md](native/THIRD_PARTY_NOTICES.md). The browser engine is a separate repository, [notolibra-engine](https://github.com/macklinhrw/notolibra-engine), under the same license.
