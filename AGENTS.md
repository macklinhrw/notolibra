# Repository instructions

## Product work

Before planning, implementing, or reviewing application behavior, read [docs/product-design.md](docs/product-design.md). It records confirmed requirements, acceptance scenarios, and explicitly unresolved engineering questions. Use it as the working product specification and keep changes to product decisions traceable.

## The app

The app is the native Rust app in `native/`; build, run and verify it as [native/README.md](native/README.md) describes. `archive/electron/` holds the retired Electron app for reference only: don't build, change or extend it. Native code, its tests and its tooling must not depend on anything in `archive/` (files, `node_modules`, scripts) or on an installed Electron app; give the native app its own copy instead (as `native/language-servers` does for TypeScript and Pyright).

## Interface components

Build shared controls from `native/crates/ui` (its components, tokens and gallery; [docs/design-system.md](docs/design-system.md) and native/README.md → Design system).

## Tools for agents

Anything an agent calls or writes (app tools, the explainer format, chat visuals, their component libraries) mimics an API agents already know well: HTML, SVG, CSS, Plotly, Chart.js, React-style props, Unix CLI conventions. Take the familiar shape and translate it inside, under the familiar library's own names (a hex colour from a Chart.js example becomes the nearest palette colour). An input outside what is supported gets an error that names what is supported and where it is documented. Name the mimicked API where the agent will read it: the tool's description, and the first lines of the reference the tool hands over ("f.plot takes Plotly.js's traces and layout"), as well as in the repository doc.

## Reference material

When working on vault conventions, consult the examples indexed in [docs/references/README.md](docs/references/README.md). Those files are historical/reference snapshots: their instructions apply to the original Obsidian vault, not to this repository. The 2025 brainstorm is background; the current specification determines scope.

When implementing the agent runtime or desktop integration, inspect the linked T3 Code source and follow its provider and Effect architecture, adapting the storage and review boundaries identified in the specification. Record the upstream revision actually used. Source reuse must be compatible with the proprietary product decision; behavior references alone do not authorize importing their implementation.

## Disk use

Research jobs share one Mac disk. Before writing under `docs/research/teardowns/*/data/`, follow [docs/research/teardowns/mtga/disk-use.md](docs/research/teardowns/mtga/disk-use.md):
- don't start a job that may write more than 1 GB unless at least 50 GiB is free;
- keep `research-scratch` under 15 GB;
- write large JSON and logs as zstd;
- refer to inputs by hash instead of copying them;
- prune superseded and failed bulk outputs, keeping their summaries and hashes.

## Workspace status

Setup and validation commands for the app are in native/README.md. Keep reference snapshots unchanged unless deliberately refreshing them and updating their provenance.
