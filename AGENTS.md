# Agent instructions

## The app

The app is the Rust workspace in `native/`. Build with `cargo build -p notolibra-native` (build the app, not a single applet crate: features resolve differently and gpui rebuilds). Package with `cargo run -p bundle [-- --no-engine]`. Setup, run and verification commands are in [native/README.md](native/README.md).

## Product work

Product behaviour is specified in [docs/product-design.md](docs/product-design.md) and the feature docs in `docs/`. Read the relevant one before planning, implementing or reviewing a behaviour change, and update it with the change, so product decisions stay traceable.

## Interface components

Build shared controls from `native/crates/ui` (its components, tokens and gallery; [docs/design-system.md](docs/design-system.md) and native/README.md → Design system). `crates/app/build.rs` fails the build if new hand-styled UI exceeds the design-debt budget.

## Verification

Prove UI changes with a verification run (native/README.md → Background verification), not by assertion.

## Tools for agents

Anything an agent calls or writes (app tools, the explainer format, chat visuals, their component libraries) mimics an API agents already know well: HTML, SVG, CSS, Plotly, Chart.js, React-style props, Unix CLI conventions. Take the familiar shape and translate it inside, under the familiar library's own names (a hex colour from a Chart.js example becomes the nearest palette colour). An input outside what is supported gets an error that names what is supported and where it is documented. Name the mimicked API where the agent will read it: the tool's description, and the first lines of the reference the tool hands over ("f.plot takes Plotly.js's traces and layout"), as well as in the repository doc.

## Reusing code

When implementing the agent runtime or desktop integration, the linked T3 Code source is the reference for provider behaviour; record the upstream revision actually used. Code reused from other projects must be compatible with GPL-3.0-or-later; record it in `native/THIRD_PARTY_NOTICES.md`.
