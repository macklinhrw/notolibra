# Settings surface

Mode: Operate.

User direction: an Obsidian-style settings screen with General, Editor, Appearance, Files & links, and Hotkeys; sensible working controls for existing capabilities. Preserve the incumbent dark desktop identity.

Contract: a large two-column modal, category navigation and search on the left, descriptive setting rows on the right, fixed close/save feedback, and a scrollable content region. Keep familiar native selects, ranges, switches, and keyboard shortcuts. App chrome stays compact; note typography has a live sample. No unsupported feature toggles. Hotkeys are a reference, not a remapping editor.

Behavior: preferences belong to the current vault and persist in readable `.second-brain/settings.md`, preserving unknown properties and prose. Controls commit changes; inbox paths require an explicit Save folder action so incomplete paths are not written. The dialog must distinguish unsubmitted paths from saved preferences. Escape/close returns to the workspace; no closing during an in-flight write. Cmd/Ctrl-comma opens settings. Search must expose working matching controls across all categories. Retain note drafts and avoid a vault-wide scan for own settings writes.

Quality bar: all categories reachable, no clipped controls at desktop minimum size, visible keyboard focus, actionable save errors, no false saved status, correct persistence and control effects after reopening. Dark graphite surfaces, existing pale-blue interaction accent, existing Lucide icons, restrained row separators. No marketing composition, card grid, decorative preview rails, or detached sample labels.

Validation: `npm run test:settings`, `tests/settings.test.ts`, and the settings/vault regression tests. The UI test creates an isolated temporary vault; screenshots are under `.impeccable/review/brain-settings-*.png`. Never use a personal vault as the test fixture.
