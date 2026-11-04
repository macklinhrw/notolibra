# Notolibra

A Markdown knowledge workspace shared by a human and AI: notes, a browser, PDFs and books, chat, drawings and other applets in one native app.

**The app is [`native/`](native/)**, a Rust app drawn by gpui. All current work happens there. Build, run and check it from [native/README.md](native/README.md).

| Folder | What it holds |
| --- | --- |
| [`native/`](native/) | The app: its crates, vendored dependencies, build scripts, and the fixtures its checks read (`native/fixtures`). |
| [`docs/`](docs/) | The product specification ([docs/product-design.md](docs/product-design.md)), feature docs and research. Some docs describe the Electron app; their `src/`, `electron/` and `tests/` paths are under `archive/electron/`. |
| [`scripts/`](scripts/) | Tooling the native app and research still use: Learn's readings and prompt builders (`scripts/learn`), search evaluation (`scripts/search`), research (`scripts/research`) and teardowns (`scripts/teardowns`). `cd scripts && npm install` installs their Node packages. |
| [`mockups/`](mockups/) | Design mockups. |
| [`archive/electron/`](archive/electron/) | The retired Electron app (Second Brain 0.2.x), kept for reference. Not built or changed. Its scripts, where docs still cite them as `archive/electron/scripts/…`, run from inside that folder. See [its README](archive/electron/README.md). |

Repository rules for agents are in [AGENTS.md](AGENTS.md).
