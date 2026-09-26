# Stable note scrolling — Preview 0.2.30

The scrolling regression fixture uses a real desktop editor with 60 sections of prose, nested bullets, tables, and callouts. Before the fix, the note changed height by as much as 9,864 pixels after a scroll frame; an eight-section reproduction still changed by 1,128 pixels. Completing the Markdown parse removed the largest contraction, but newly mounted rich blocks still added up to 914 pixels in the smaller case.

Two causes were confirmed: preview decorations were built from a partial, viewport-driven parse; unmounted table/callout widgets had no height estimate and mounted empty while React rendered asynchronously.

The editor now prepares and caches its tree by state with a 40 ms parsing budget. Tables and callouts share a per-editor preview cache: safe React-generated markup is measured offscreen at the actual content width and passed to CodeMirror as the block's estimated height. Visible widgets mount with that markup already present and hydrate it for interaction. Updates arriving before hydration completes are queued; disposal waits for that commit. Cache entries no longer used by the current document are discarded; resizing invalidates measurements. Scrolling alone no longer rebuilds all inline preview decorations.

This retains CodeMirror virtualization and supported APIs; there is no dependency patch, full-document DOM rendering, text-width change, or global scroll-handler workaround. The hidden measurement nodes exist only during a synchronous layout measurement and are inert and inaccessible. The HTML comes from the existing escaped React/Markdown renderer, not raw note HTML.

Validation: `npm run test:note-scrolling` scrolls forward/backward by ordinary and large increments at 1380 px and 940 px window widths, records empty visible widgets/gaps and geometry changes between frames, and checks Read mode. The fixed fixture reports zero height changes, visible-text shifts, empty preview blocks, or visible virtual gaps at both widths. Existing table and callout interaction suites and the unit suite remain part of validation. Media whose dimensions are not known until loading can still change size; huge notes that exhaust the bounded parse budget retain incremental parsing.

The 136-test unit suite, desktop table interaction suite, and callout interaction suite pass. The existing 10,007-note first-open fixture measured 87–114 ms across six previously unopened 19.9 KB course notes, within its 150 ms target.
