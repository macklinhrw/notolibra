# Logseq editor reference — version 0.1.8

Macklin requested persistent live-preview bullets and then explicitly selected Logseq's padding, spacing, and typography on September 21, 2026. This supersedes the earlier Obsidian-specific note typography; the existing application colors, navigation, and Properties layout remain.

Reference: Logseq source revision `50e184962fb5e28f20c0ec34013284ecd09db8db`. Logseq was not installed for direct inspection. These are current pinned source defaults at normal browser sizing, without a custom theme; they are not a claim of full parity with a particular installed release. No Logseq application implementation was imported.

| Measurement | Reference and application choice |
| --- | --- |
| Body font | Inter, 16px, line height 1.5 (24px) |
| Single-line list item | 2px top/bottom padding, 28px total |
| Note column | 960px maximum including 8px inner horizontal padding |
| Desktop outer padding | 32px top/left/bottom, 16px right; narrower windows use 24px left |
| Bullet | 6.4px diameter, 16px slot plus 4px text gap |
| Nesting | 30px per level |
| Headings | 32/24/19.2/16/13.28/12px, weight 600; H1/H2 have a divider |
| Filename title | 36px, weight 500 |

Logseq also reserves 22px for collapse controls. This app has no block-collapse control yet, so it uses the 20px marker-and-gap width without that empty rail. Numbered lists reserve enough width for their numbers. Wrapped and continued lines align with the text. H3 uses a consistent 24px line height across writing and reading, matching the upstream editing height rather than switching to its shorter rendered height. Authored blank Markdown lines remain visible; notes retain prose as well as outlines.

Version 0.1.9 correction: Macklin rejected the widened column and heading dividers. The application now uses a 700px maximum note column and no H1/H2 underline. The table above records the upstream reference and original 0.1.8 choices; these two application choices are superseded. Other font and list metrics remain.

## Sources

- [Typography defaults](https://github.com/logseq/logseq/blob/50e184962fb5e28f20c0ec34013284ecd09db8db/src/main/frontend/shui/vars-classic.css#L4), [body font and line height](https://github.com/logseq/logseq/blob/50e184962fb5e28f20c0ec34013284ecd09db8db/src/main/frontend/common.css#L17).
- [Outer spacing](https://github.com/logseq/logseq/blob/50e184962fb5e28f20c0ec34013284ecd09db8db/src/main/frontend/components/container.css#L59), [column width and inner spacing](https://github.com/logseq/logseq/blob/50e184962fb5e28f20c0ec34013284ecd09db8db/src/main/frontend/components/container.css#L507).
- [Block padding](https://github.com/logseq/logseq/blob/50e184962fb5e28f20c0ec34013284ecd09db8db/src/main/frontend/components/block.css#L1041), [nesting](https://github.com/logseq/logseq/blob/50e184962fb5e28f20c0ec34013284ecd09db8db/src/main/frontend/components/block.css#L640), [bullet sizing](https://github.com/logseq/logseq/blob/50e184962fb5e28f20c0ec34013284ecd09db8db/src/main/frontend/components/block.css#L1273), [heading scale](https://github.com/logseq/logseq/blob/50e184962fb5e28f20c0ec34013284ecd09db8db/src/main/frontend/components/block.css#L1095).
- [Keyboard commands](https://github.com/logseq/logseq/blob/50e184962fb5e28f20c0ec34013284ecd09db8db/src/main/frontend/modules/shortcut/config.cljs): Enter creates an item, Shift-Enter adds a line, Tab/Shift-Tab adjust nesting.

Inter 4.1 static regular, medium, semibold, and corresponding italic faces come unmodified from the [official Inter release](https://github.com/rsms/inter/releases/download/v4.1/Inter-4.1.zip). They are bundled locally in `public/fonts/` with the SIL Open Font License and copyright notice. No network font request is needed.

## Empty-list editing correction — 0.2.11

Consulted the same pinned revision's [editor deletion tests](https://github.com/logseq/logseq/blob/50e184962fb5e28f20c0ec34013284ecd09db8db/src/test/frontend/handler/editor_async_test.cljs#L169). They explicitly expect Backspace to delete an empty block and focus the previous block. This app adapts that behavior to empty Markdown leaf items: remove the line, preserve sibling indentation, and focus the previous line. Forward Delete instead focuses the next item's text. Items containing children retain the existing subtree behavior. No Logseq implementation was copied. Separately, live text input restores the required separator after a bare list marker, and Enter preserves tab indentation for unordered items.


## Inline tag appearance — 0.2.26

Consulted the previously retained source snapshots at the same pinned revision, especially [common.css tag styles](https://github.com/logseq/logseq/blob/50e184962fb5e28f20c0ec34013284ecd09db8db/src/main/frontend/common.css#L474) and [block-body overrides](https://github.com/logseq/logseq/blob/50e184962fb5e28f20c0ec34013284ecd09db8db/src/main/frontend/components/block.css#L1516). The reference uses accent-colored compact inline tags; block text restores normal font size and full opacity. This app keeps its purple palette, adds a subtle rounded tint and two pixels of horizontal clearance, and retains ordinary editable text instead of interactive page-link widgets. No Logseq implementation was imported. Current upstream pages could not be fetched; this comparison uses the pinned local snapshots, not a claim about newer releases.

## Outliner Enter, Tab and Shift-Tab — native app, October 20, 2026

Macklin asked the native editor to copy Logseq's behavior for "tabbing/untabbing creating new bullets and where those bullets go". Consulted the same pinned revision: [`keydown-new-block`, `insert-new-block!` and `insert-as-sibling?`](https://github.com/logseq/logseq/blob/50e184962fb5e28f20c0ec34013284ecd09db8db/src/main/frontend/handler/editor.cljs) and [`indent-outdent-blocks`](https://github.com/logseq/logseq/blob/50e184962fb5e28f20c0ec34013284ecd09db8db/deps/outliner/src/logseq/outliner/core.cljs), with `:editor/logical-outdenting?` left at its default (unset, so direct outdenting). Behavior only; no Logseq code was imported (`crates/editor_core/src/lists.rs`).

- **Enter** splits the item at the caret: the text after it (left-trimmed) becomes a new item. An item whose children are showing gets it as its first child; a leaf or a collapsed item gets it as the next sibling after its subtree. At the start of the text, an empty item opens above and the caret stays. An empty nested item outdents when it is the last child and opens another empty sibling otherwise.
- **Tab** makes the item the last child of the item above, unfolding that item when collapsed. **Shift-Tab** moves the item to its parent's level, and the siblings after it become its children.
- **Bullet focus** (zoom): new items stay inside the focused item, which does not move, and nothing outdents out of it.
- **Adapted for Markdown:** Enter on an empty top-level item ends the list instead of opening another item, because a note mixes lists with prose and headings. Ordered items after a new one are renumbered, and tasks continue unchecked. When outdenting changes the item's content column (`1.` versus `-`), the following siblings are re-indented so that they nest.

