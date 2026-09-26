# PDF annotations

Mode: Operate / Read.

Keep the existing graphite PDF chrome, pale-blue controls, Lucide icons and PDF++
annotation colors. The task is tracing a highlighted passage to every source note,
then browsing related annotations without losing the reader's place.

The sidebar has a compact view switcher, explicit title and reference/source count,
search and group/filter controls, followed by a separately scrolling result list.
Group headings precede quiet rows separated by rules; each row distinguishes source
title, path, heading context, excerpt, and two destinations (PDF page/passage or the
source note). Color supplements the explicit annotation kind. Empty/filter states
explain recovery. Clicking a passage scopes results to its sources; Show all restores
the full collection. Text remains selectable through highlight overlays.

Resize from the entire sidebar edge, with keyboard equivalents, remembered pane
width and Escape cancellation. Narrow PDF panes use an overlay with an explicit
close control; navigating to a passage reveals the reader. Keep rows bounded in
batches of 50, preserve cached annotation data, and avoid pointer-move geometry
work. See `docs/pdf.md` and `test:pdf-annotations` for acceptance and measurements.
