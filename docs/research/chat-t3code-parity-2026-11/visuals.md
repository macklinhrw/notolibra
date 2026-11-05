# Chat applet: visual audit against T3 Code (67eebaca2, 2026-11-05)

Read-only audit. Compares Notolibra's native Chat applet (worktree `t3-fc7055de`, branch `t3/chat-applet-t3code-parity`) with T3 Code's web UI at `67eebaca2`. Each item gives the T3 source, our source, a classification and a change written in our terms.

**Classification**
- **(a)** We're missing it.
- **(b)** Ours differs and T3's is better (the reason is given).
- **(c)** Ours is deliberately different or better. Keep it.

**Paths**
- `T3/` = `…/scratchpad/t3code/apps/web/src/`
- `CH/` = `native/crates/applets/chat/src/chat/`
- `NE/` = `native/crates/note_editor/src/`
- `UI/` = `native/crates/ui/src/`

T3's metrics are Tailwind at a 16 px root. T3's defaults: interface 16 px, prompt 14 px, code 13 px (`packages/contracts/src/settings.ts:162,170,178`). Chat prose is `text-sm` (14 px), so T3's pixels map straight onto ours.

**Context that changes priorities.** Our chat pane docks beside documents at 360–520 px by default (native/README.md → Chat applet). The narrow layout is therefore the common case: T3's `< 640 px` metrics matter more than its 46 rem lane.

---

## 0. Cross-cutting findings (read first)

1. **The chat draws no motion at all.** `grep` finds no `with_animation`, `Spinner` or shimmer anywhere under `CH/`. A running step shows a static `loader-circle` icon (`CH/pane/work_log.rs:379`), which reads as a frozen spinner. Hover reveals (`opacity(0) → group_hover(1)`) snap. T3 has:
   - a text shine on live tool labels (`T3/index.css:552-578`, `live-tool-shine`, 2.2 s, steps(30));
   - a sweeping highlight over "Thinking", "Compacting" and worktree setup (`T3/index.css:580-660`, `live-activity-focus`; overlay in `T3/components/chat/TimelineRowParts.tsx:43-54`);
   - a 600 ms opacity fade on each newly streamed Markdown block (`T3/index.css:2203-2216`);
   - 200 ms opacity transitions on every hover-revealed action row (`T3/components/chat/TimelineUserMessageRow.tsx:1044-1045`, `TimelineAssistantRows.tsx:170-175`);
   - chevrons that rotate 90° over 200 ms (`TimelineWorkEntryRow.tsx:505-510`);
   - stepped, duty-cycled status pulses (`T3/index.css:232-235, 316-345`).

   **(a)**, P0/P1. This needs ui-crate primitives (§8).
2. **Floating-material violations.**
   - The model picker (`CH/model_picker.rs:612-625`: `bg(surface)`, `rounded(10)`, `shadow_lg`) and the settings/permissions menu (`CH/pane.rs:1243-1257`: `w 280`, `rounded 10`, `bg(pal.surface)`, `shadow_lg`, hand-built 6 px-padded rows) bypass `ui::floating_surface` and `MenuRow`.
   - The `@`/`$`/`/` drawer (`CH/pane/context.rs:897-912`) is a hand-built `bg(surface)`, `shadow_lg` tab.

   AGENTS/memory rule: every floating surface uses the floating material. **(b)**, P0.
3. **Hand-rolled controls instead of `crates/ui`.** All of the following are bare `div()`s with their own heights, radii and hover fills, with no focus ring, no pressed state, no disabled state and no motion:
   - composer attach buttons (`CH/pane/context.rs:749-751`);
   - model trigger (`CH/model_picker.rs:31-50`);
   - traits trigger (`:54-71`);
   - permission chip (`CH/pane/keys.rs:264-283`);
   - send/stop (`CH/pane/queue.rs:177-197`);
   - message meta buttons (`CH/pane/message_menu.rs:20-33`, `CH/pane/select.rs:330-341`);
   - fold and work rows.

   The model picker and traits trigger also read the note palette (`Var::NoteMuted`, `Var::Hover`) instead of `ui::Colors`. **(b)**, P0. Move them to a new `ui::ComposerControl` (§4) and `ui::Button` (ghost, xs).
4. **Lane width and gutters don't match the composer.**
   - Timeline column: `(width − 40).min(680)` (`CH/pane.rs:937`, and again at `:1577`).
   - Composer shell: `max_w(720)` with `px(16)` (`CH/pane.rs:1418-1419`).
   - So the composer is 40 px wider than the text above it at full width, and 8 px narrower per side in narrow panes (16 vs 20).
   - T3 uses one lane for both: `--chat-content-max-width: 46rem` = 736 px (`T3/index.css:131, 952-957`). Gutters are 12 px below 640 px and 48 px at 640 px and above (`T3/index.css:2532-2567`).
   - **(b)**, P0. One constant `CHAT_LANE = 736` for timeline, composer, foot and banners. Gutter = `if width < 640 { 12 } else { 48 }`. Derive `column` and the minimap's `persistent` test from it.
5. **Markdown rhythm is the notes' Reading view, not chat's.** It is too airy and its headings are far too big for 14 px chat (§2.2). **(b)**, P0.
6. **Approvals moved into the timeline upstream** (T3 `1f8530ec3`, `TimelinePendingApprovalRow.tsx`). Ours are still a warning banner on the composer (`CH/pane.rs:1116-1203`). **(b)**, P1 (§5).

---

## 1. Overall layout

| Surface | T3 | Ours | Class | Change |
|---|---|---|---|---|
| Lane max width | 736 px for timeline and composer alike (`index.css:131`). A "wide" setting gives 72 rem, "full" 100 % (`:2280-2288`). | 680 timeline, 720 composer (`pane.rs:937, 1419`). | (b) | §0.4. Optional: a Wide/Full chat-width setting later (P2). |
| Gutters | 12 px below 640, 48 px from 640 up. The minimap sits in the gutter (`index.css:2532-2567`). | 20 px always (`width − 40`); composer 16 px. | (b) | §0.4. In a 400 px pane T3's column is 376; ours is 360 (prose) and 368 (composer). |
| Timeline top/bottom | List header `h-3 sm:h-4`, 12/16 px (`MessagesTimeline.tsx:155`). The timeline scrolls *under* a translucent header (`topbar-scroll-fade`, a 24 px mask, `index.css:477-508`) and under the composer (overlay). | `pt 12` on row 0, `pb 20` on the last (`pane.rs:1060-1063`). Header, timeline and composer are stacked flex children. | (c) structure / (a) fade | Keep the stacked layout: an overlaying composer would be a non-modal overlay, which our rules forbid. **Add** a 16–24 px top fade mask under the header and a 12 px bottom fade above the composer: a `ui::ScrollFade` edge, painted as a gradient of `pal.document` → transparent. P2. |
| Row spacing | Message `pb-4` (16), assistant without meta `pb-2` (8), grouped messages `pb-1` (4), folds and "Working" `pb-1.5` (6), work rows 0 (they own their spacing) (`MessagesTimeline.tsx:1434-1455`). | 14 everywhere except reply chunks (`pane.rs:1063`). | (b) | Table-driven `row_gap(kind, next)`: User→* 16; Assistant(with meta) 16, (no meta) 8; Fold/Working 6; Work 0, plus WorkLogBlock's own `pb-2`/`pb-1` (8/4, `WorkLog.tsx:24-33`); back-to-back user messages 4 (and grouped corners, §2.1). P1. |
| Thread header | 52 px topbar (`index.css:126`, `WorkspacePageHeader.tsx:17`). A breadcrumb `Project / Title`, 14 px; the title is a button opening the thread menu, with a 14 px chevron that fades in on hover (`ChatHeader.tsx:380-405`). No bottom border: the content fades under it. | 40 px; title `BodyStrong` (13 px semibold) at 4 px inset; icon buttons for list, note, agents and new (`pane.rs:1072-1089`). | (c) height / (a) title menu | 40 px suits a docked pane; keep it. Make the title 14 px medium (`Type::Large` + `CONTROL_WEIGHT`), not 13 semibold. Make it a ghost button opening the chat menu (rename, pin, settle, fork, copy link) with a hover-revealed chevron-down 14 px. P2. |
| Empty / new chat | **Hero**: the composer is *vertically centred* in the pane (`ChatView.tsx:3505-3509`, `items-center`). Above it sits a headline 24 px (`sm:` 30 px), **normal** weight, `tracking-tight`, foreground (`DraftHeroHeadline.tsx:421`), "What should we work on?", with a 14 px sub-line 8 px below (`:432`). The composer animates to the bottom on first send (`useDraftHeroLayoutTransition`). | Text at `mt 96`: 18 px semibold "Think it through with Claude" plus a 13 px secondary line (`pane.rs:1091-1106`). The composer stays docked at the bottom. | (b) | Centre the composer in an empty chat. Put the headline above it in `Type::Display` (24/32) at **normal** weight, with an optional `Type::Large` muted sub-line. On send, slide the composer down over `motion::SLOW` (260 ms, ease-out); this needs a layout-transition helper (§8). In panes under about 480 px, keep the composer docked but still drop the semibold. P1. |
| Scroll to end | A glass `Button xs` (24 px, 12 px text, chevron-down 14 px) centred over the composer, `py-1.5`, with a muted "· summary" (`TimelineOverlays.tsx:26-55`). | `floating_surface().rounded_full().p(1)` around a ghost xsmall button at `top −34`, with a trailing chevron (`pane.rs:1492-1512`). | (c) ≈ parity | Fine. Put the chevron **leading**, as T3 does, and show the summary part in `muted_foreground`. Fade in and out over 120 ms. P2. |
| Minimap | 8 px strips, 48 px gutter persistence, a 320 px glass preview card, `rounded-xl`, `p-3`, title 14/20 medium plus a 3-line muted preview (`TimelineMinimap.tsx:207-262`). | A port of upstream 3b95e7831 with the same constants (`CH/pane/minimap.rs:20-26`). | (c) parity | No change. Re-derive `persistent` from the new gutter (§0.4). |
| Drag-and-drop overlay | Over the timeline: `inset-2`, `rounded-2xl`, a 2 px **dashed** primary/60 border, primary 3.5 % fill, and a centred pill (`rounded-full`, primary/25 border, `px-4 py-2.5`, 14 px medium, paperclip 16 px) reading "Drop files to attach" (`TimelineOverlays.tsx:5-20`). Over the composer: `bg-accent/45` plus a 1 px inset primary/70 ring (`ChatComposer.tsx:3243-3244`). | Only the composer border turns accent on `drag_over` (`CH/pane/context.rs:958`). There is no pane overlay, and dropping on the timeline does nothing visible. | (a) | Add a pane-wide drop target: an inset-8 dashed 2 px `pal.primary.opacity(0.6)` rounded 16 frame, `primary.opacity(0.035)` fill, and a centred `floating_surface` pill. On the composer: `bg(hover)` plus an inset 1 px primary ring. Needs `border_dashed` (already used in `chat_list.rs:817`). P1. |
| Narrow layout | Below 640 px the composer footer shrinks controls to `xs` (24 px, 12 px) and collapses overflow into a menu (`ComposerControlsBar.tsx:154`, `CompactComposerControlsMenu`). | Controls are always 28 px / 12 px; the model label is capped at 140 px. | (b) | §4.5. P1. |

---

## 2. Messages

### 2.1 User message

| Item | T3 | Ours | Class | Change |
|---|---|---|---|---|
| Bubble shape | `rounded-2xl` (16), `p-3` (12 all round), `max-w-[80%]`, `bg-message` (dark: neutral-950 + 8 % white) (`TimelineUserMessageRow.tsx:855-866`). | `rounded 16`, `px 14 py 9`, max `min(85 %, 560) − 28 + 28`, bg `mix(fg, doc, 0.09)` (`pane.rs:1019, 125-128`). | (b) small | Padding 12/12; max width 80 % of the lane, no 560 cap. A 560 cap in a 736 lane is 76 %, close, but in narrow panes 80 % is what T3 gives. The colour is parity. P1. |
| Grouped bursts | Consecutive user messages: `rounded-tr-md` / `rounded-br-md` on the joined corners (6 px), `pb-1` between them, one shared steer label (`:858-859`, commit f012fa210). | Each bubble is independent, 14 px apart. | (a) | When `next` is also a user message, square the bottom-right corner to 6 and the next one's top-right to 6; gap 4. gpui `rounded_tr/br`. P2. |
| Images | Standalone shapes **above** the bubble (b8397e5ca). A lone image is h 192 px, auto width (min 96), `rounded-2xl`, and the bubble's top-right squares to 6. 2–4 images form a 320 px collage with 1 px gaps on `black/9` (`white/12` dark), heights 12 rem / 6 rem, `rounded-2xl` (`:660-680, 690-745`). | Inside the bubble, fixed 240×180 (single) or 120×90 tiles, `rounded 10`, a 1 px `input` border, `mb 6` (`CH/pane/context.rs:973-1000`). | (b) | Move media out of the bubble, above it, right-aligned. Lone: h 192, width from aspect (clamp 96…80 % of the lane), radius 16, no border; square the bubble's TR corner. Collage as T3's grid. A `ui::MediaGrid` would also serve the composer strip. P1. |
| Files | File-only messages show as **file cards**: `w-64`, `rounded-2xl`, `bg-message`, `py-2 ps-2 pe-1`, a 36 px icon tile (`rounded-lg`, `bg-background/60`), name 14 px medium (underlined on hover), size 12 px muted (`:114-152`, 1da41f949). | `attached_chip` pills inside the bubble (`CH/pane/attach.rs:389-401`). | (b) | Add `ui::FileCard` (icon tile 36, `radius::LG`, two lines). Use it for files without text; keep chips when there is text. P2. |
| Long messages | Collapse past a threshold: `max-h-44` (176 px) with a 28 px bottom fade mask, and a ghost-muted xs "Show full message" / "Show less" button, right-aligned, `mt-1.5` (`:1102-1170`). | Always shown in full. | (a) | Clip at 176 px with a gradient overlay (bubble colour → transparent, 28 px) and a `Button::ghost().xsmall()` toggle. P1. |
| Actions row | Below the bubble, right-aligned, `pe-1`, `max-w-80%`, 12 px tabular. Order: timestamp (muted, tooltip with the full date) · Edit from here (**pencil**, ecea6ca3e) · Copy · Copy prompt link. Ghost-muted xs buttons with 12 px icons; a copied check turns `text-primary`. `opacity-0 → 100` over **200 ms** on hover or focus-within (`:779-822, 1022-1045, 1084-1100`). When grouped and wide (container ≥ 37 rem), actions float *left of* the bubble, vertically centred (`:1018-1026`). | Time 11 px · copy · rewind (`rotate-ccw`) · fork · link. Hand-built 22 px squares, 13 px icons; the row is `min_h 22`; opacity snaps (`CH/pane/select.rs:326-360`, `message_menu.rs:20-70`). | (b) | Text `Type::Small` (12/16) for the time. Use `ui::Button::ghost().xsmall()` (20 px) or a 24 px icon size with 12 px icons. Icon `pencil` for Edit from here. Copied → `pal.primary`. Fade 200 ms (`motion` helper). Keep Fork: our addition, (c). P1. |
| Steer marker | 12 px muted, `redo-2` 12 px, `me-1`, tooltip (`:1053-1067`). | Same (`pane.rs:1005-1017`). | (c) parity | — |

### 2.2 Assistant typography (`NE/message_markdown.rs`, `NE/editor/reading.rs`, `NE/editor/layout.rs`)

T3 root: `text-sm leading-relaxed`, so 14/22.75, at **90 % foreground** (`T3/components/ChatMarkdown.tsx:1760-1765`). The row has `px-1 py-0.5` (`TimelineAssistantRows.tsx:39`). User text uses 100 % (`TimelineUserMessageRow.tsx:1192`).

| Element | T3 (`T3/index.css`) | Ours | Class | Change |
|---|---|---|---|---|
| Body | 14 / 22.75, fg 90 % | 14 / 22.4 (`message_markdown.rs:66-68`), fg 100 % | (b) minor | Line height 22.75 → 23 (or keep 22.4). Paint reply prose at `document_foreground` 90 %; this needs a `Theme::text` override for chat. P2. |
| Block margins | p, ul, ol, blockquote, pre, table: `0.65rem` (10.4) top and bottom, collapsing; first/last child 0 (`:1870-1887`) | p bottom **16**; lists 4/4; blockquote **16/16**; pre **16/16**; hr **24/24** (`reading.rs:82-106`). Fixed px, written for 16 px notes. | (b) | Chat rhythm table: p 0/10, lists 10/10 (nested 0), blockquote 10/10, pre 10/10, table 10/10, hr 16/16. Add `Metrics.rhythm: Rhythm::{Note, Chat}` consumed by `reading::edges`. **P0**: this is the most visible density gap. |
| Headings | Margin 20 top / 8 bottom, weight 600, line height 1.3. h1 **20**, h2 **18**, h3 **16**, h4–h6 **14**, h6 muted (`:1893-1925`). Message headings are offset (`headingLevelOffset = 3`), so a reply's `#` is semantically h3 but sized by these rules. | Scales 2 / 1.5 / 1.2 / 1 / 0.83 / 0.75 em, so h1 **28**, h2 **21**, h3 16.8, h5 11.6, h6 10.5; line heights 1.38 / 1.25 / 1.5; margins 4 / 8 (`layout.rs:649-661`, `reading.rs:82-83`). | (b) | In chat metrics: sizes 20/18/16/14/14/14, line height 1.3, margins 20/8 (first child 0), h6 muted. h5/h6 *smaller* than body is wrong in chat. **P0**. |
| Lists | `ul` padding 20, disc → circle → square; `ol` padding 20 (wider for long markers), decimal → lower-alpha → lower-roman; `li + li` margin 4; tabular markers (`:1927-2018`) | Bullet widgets; `li` padding 2/2; numbered text at 20 (`layout.rs:688-697`) | (c) ≈ | Check that nested markers change shape (circle, square; a, i). Ensure li spacing is 4 total (ours 2 + 2: OK). P2. |
| Inline code | `0.85em`, radius 4, padding `0.1em 0.35em`, bg = **fg 10 %**, fg colour = foreground, 1 px transparent border (`:2128-2137`) | 0.85, radius 4, pad_y 2, bg `theme.code_background`, colour `code_text` (`layout.rs:1043-1053`, `view.rs:4531`) | (c) ≈ | Use fg 10 % for chat inline code so it reads on any theme's document (`code_background` can be close to the document colour). P2. |
| Code block frame | `my 10.4`, **rounded-lg 8**, `overflow-hidden`, bg `secondary` (light) / **`input/32`** (dark, *no border*), `leading-snug` (1.375). Pre padding `0.8rem 0.9rem` (12.8 / 14.4). Code 13 px (`MarkdownCodeBlock.tsx:68`, `index.css:2143-2152, 2173-2178, 1797-1800`) | **Square** fill of `code_background` per line (`view.rs:4369-4374`, `paint_quad(fill(...))`, no radius); padding 16 all round (`layout.rs:676-678, 715`); code 12.5 / 20 | (b) | Paint one rounded rect (radius 8) per block, not per-line fills: this needs a block-level chrome pass in `message_markdown`. Padding 12 v / 14 h; code 13 / 18 (1.375). Dark themes: fill `input` at 32 % alpha (≈ `pal.foreground.opacity(0.06)`), no border; light: `secondary` + border at 70 %. **P0**. |
| Code block header | **Always-visible** header row, `pt-1.5 pr-1.5 pl-3`. Left: language (or fence title with a file icon) in **mono 11 px** at 72 % fg. Right: `ghost-muted icon-xs` buttons, Wrap (pressed = `secondary`), Run in terminal, Copy (12 px icons; MorphIcon copy→check) (`MarkdownCodeBlock.tsx:72-90, 186-262`) | No language label. A hover-only toolbar floats over the top-right, in a bordered `background` box with 2 px padding (`CH/pane/block_actions.rs:118-130`). Code wraps by default. | (b) | Reserve a 28 px header strip inside the rounded block: language label (`MONO`, 11 px, `foreground` 72 %) at left 12; right-aligned `Button::ghost().xsmall()` Wrap (selected) and Copy, **always visible** with no box. The header doesn't take part in selection. **P0/P1**. |
| Tables | Full width, `border-collapse`, **14 px** (same as body). Cells padding 7.2 / 12 with the **outer columns flush** (padding-inline 0 on first and last). **Row separators only**: header bottom border and each row's bottom border at border 60 %. Header semibold, **no fill**. Top-aligned, `text-wrap: pretty`, cell max-width 384 px. A scroll fade for overflow. The copy button sits **below** the table, right-aligned, `mt-0.5` (`index.css:2225-2270`, `MarkdownTable.tsx:37-62`) | Full grid (1 px borders round every cell) with a **filled header row** (`code_background`) and 12 px cell insets (`NE/editor/blocks.rs:650, 677, 690-705`); the hover toolbar over the top-right | (b) | Add a chat table style (`BlockSpec.style: Grid \| Rules`) for `Rules`: separators only at `border.opacity(0.6)`, no header fill, first/last column inset 0, cell padding 7/12, top-aligned. Put the Copy menu button under the table (right-aligned) instead of on hover. Keep Grid for notes. **P1**. |
| Blockquote | `border-inline-start: 2px` at currentColor 35 %, `padding-inline-start 0.8rem` (12.8), colour inherit (`:2063-2067`). GitHub alerts: `border-s-2 ps-3`, title row 14 px medium + 14 px icon in the alert's colour (`ChatMarkdown.tsx:984-998`) | 2 px `theme.border` bar; text at `2 + font_size` = 16 px (`view.rs:4376-4380`, `layout.rs:679-681`) | (b) minor | Bar colour = text colour at 35 % (reads in every theme); indent 13. Callouts are already Obsidian-style: (c). P2. |
| Links | `info-foreground` (blue 400 in dark), no underline; on hover a **dotted** underline (radial-gradient dots, 4 px period) (`:2036-2061`) | `theme.link`, underline per the note theme | (c) | Keep the theme's link colour. Optionally a dotted underline on hover only. P2. |
| File links | `chat-markdown-file-link`: an inline chip with a file icon (`MarkdownFileLink.tsx`) | Wiki links and vault paths as links; chips for context | (c) | — |
| hr | Readable in dark: `border-color: muted-foreground` (`:2074-2078`) | `theme.border` | (b) minor | Use `muted_foreground` at about 50 % in chat. P2. |
| Strong | 600 | Semibold | parity | — |
| Footnotes | 12 px muted section with a top rule; refs are 11 px semibold tags (`:2100-2126`) | Reading view's | P2 | — |

### 2.3 Reasoning, streaming, turn folds and meta

| Item | T3 | Ours | Class | Change |
|---|---|---|---|---|
| Reasoning | A work-log row with a **brain** icon. Collapsed, the label is the thought's **first line rendered as inline Markdown**, truncated, in `secondary-label`. Live: "Thinking" with the sweep shimmer. Done: "Thought"; multiple: "Thought (×3)". Expanded shows the trace (`TimelineWorkEntryRow.tsx:287-296, 421-436`; `TimelineWorkGroupRows.tsx:362-372`) | A `brain` icon row with the activity title; detail when opened (`work_log.rs:87-101, 347-351`) | (b) | Show the thought's first line (inline-rendered) as the label, and "Thinking" with the shimmer while live. P1 (needs the shimmer). |
| Live "Thinking" row | Appears when the turn is running and nothing else shows (`ThinkingTimelineRow`) | None. Only "Working for Ns" | (a) | P1. |
| Streaming indicator | No caret. New blocks fade in over 600 ms; the "Working for" header sits on the turn | A blank 22 px spacer under the streaming reply (`pane.rs:1041`) | (a) | Fade each newly appended line or block from 0 to 1 over 600 ms ease-out, only while streaming (per-line opacity in `MessageDoc` by first-paint time). P1. |
| "Working for" row | `border-b border/60`, `pb-2 pt-1`, a 24 px line, 14 px **muted**, tabular, `px-1`. Compacting: `minimize-2` 12 px + "Compacting for Ns" **with shimmer**. A "Background setup" micro chip with spinner on the right (`TimelineWorkGroupRows.tsx:280-313`) | Same structure: `turn_header` with border at 60 %, 13 px, `min_h 28`, `pb 6` (`work_log.rs:283-302, 670-684`) | (b) minor | 14 px (`Type::Large`), not 13. Shimmer on "Compacting…". P2. |
| "Worked for" fold | Button: 14 px muted, `px-1`, `rounded-md`, hover → foreground (`transition-colors`), chevron 14 px **morphs** right→down. A **timestamp** on the right, revealed on row hover (12 px muted). A skeleton (3 pill bars) while deferred work loads (`MessagesTimeline.tsx:1642-1670, 1621-1636`) | Same, 13 px, chevron `IconSize::Sm`, no timestamp (`work_log.rs:261-281`) | (b) minor | 14 px; add the hover timestamp (`ms-auto`, 12 px muted, opacity reveal). P2. |
| Assistant meta | `mt-1.5`, `gap-2`, 12 px tabular, fade 200 ms on `group-hover/assistant`. Order: status pill (non-completed: mono 10 px rounded-full) · Copy · Fork · timestamp (`TimelineAssistantRows.tsx:166-205`) | time · copy · fork · link; snaps (`select.rs:342-359`) | (b) minor | Order Copy · Fork · Link · time; 200 ms fade. P2. |

---

## 3. Work log and tool calls (`CH/pane/work_log.rs`)

T3 primitives (`T3/components/chat/WorkLog.tsx`):
- **Line** (`:52-79`): `min-h-6` (24), 14 px `leading-relaxed`, `gap-1.5` (6). Icon slot **24 px** wide (icon 16 px, stroke 2) baseline-aligned. Label `secondary-label`, truncated.
- **Row** (`:84-95`): `px-0.5` (2), `py-0.5` standalone / `py-0` grouped, `rounded-md`. **No hover fill**: only the cursor and a focus ring.
- **Details** (`:162-171`): text kind `ms-7` (28), `max-h-96`; panel kind `mt-0.5 mb-1.5 pb-2`.
- **Trailing** (`TimelineWorkEntryRow.tsx:489-515`): failed `x` 12 px · hover timestamp · chevron-right 12 px at `opacity-70`, rotating 90° over 200 ms. The chevron slot is always reserved (invisible when not expandable), so labels never shift.

| Item | T3 | Ours | Class | Change |
|---|---|---|---|---|
| Row metrics | 24 px min, 14 px, icon 16 in a 24 slot, gap 6, px 2 | `py 3 px 6`, 13 px / 18.85, icon 14, gap 8, `rounded 6`, hover `bg(hover)` (`work_log.rs:364-411`) | (b) | 14 px (`Type::Large`) / 22.75 line; a 24 px icon slot with a 16 px icon; gap 6; px 2. Keep a hover fill only on expandable rows (our affordance, (c)), at `hover` half strength. P1. |
| Grouping and summaries | Consecutive tool calls collapse into one header row with a **sentence summary**: "Read 5 files and ran 2 commands", "Changed 3 files", "Searched the web 2 times", "Used Notion integration", "…and performed 3 other actions"; at most 2 action groups by priority. Its icon is the dominant kind's. A failure tints the icon. Expanded: a virtualised list capped at `min(18rem, 50dvh)` with scroll fades (`packages/client-runtime/src/work-log/presentation.ts:445-480, 538-620`; `TimelineWorkGroupRows.tsx:240-275, 597-631`) | The last 4 steps plus a row "N earlier steps" (`work_log.rs:305-336`) | (b) | Port `summarizeToolGroup` into `chat_model::timeline` (labels: Read N files / Changed N files / Ran N commands / Searched the web N times / Searched code N times / Used N tools; ≤ 2 groups, then "performed N other actions"). Render a finished group as one `WorkLogRow` header, expanded into a list capped at 288 px with top/bottom fades. **P1**. |
| Icons per kind | read **eye**, edit **square-pen**, command **terminal**, web search **globe**, code search **search**, reasoning **brain**, subagent **bot**, MCP **hammer**/**wrench**, todo **list-todo**, question/approval **message-circle**, notification **zap** (`TimelineWorkEntryRow.logic.ts:12-40, 149-190`) | command terminal, file-change **file-pen**, tool wrench, web globe, reasoning brain, plan list-checks; reads are wrench + file chips (`work_log.rs:87-101`) | (b) | Add a read kind (or derive one from paths), shown as `eye`; edit `square-pen`; code search `search`; MCP `hammer`. Our site favicons for web tools: (c), keep. P1. |
| Running state | The label gets the **shine** sweep; the icon stays the tool's icon in `icon-muted` (`TimelineWorkGroupRows.tsx:389-421, 452-476`) | Static `loader-circle` icon (`work_log.rs:379`) | (b) | Keep the kind icon; shimmer the label (`ui::Shimmer`). If the shimmer isn't ready, use `ui::Spinner` at 14 px instead of the static icon. **P0** (a frozen spinner looks broken). |
| Failed / declined | Icon tinted **`tool-error-icon/40`** (faded red) plus a trailing `x` 12 px in the same tint; heading stays `secondary-label`. Severe failures (non-tool) turn the heading `font-medium text-destructive` with `circle-alert` (`TimelineToolActivityIcon.tsx:30`, `TimelineWorkEntryRow.tsx:357-375`) | Icon full `danger`, plus a right-side "Failed"/"Declined" label 11 px in danger with an `x` (`work_log.rs:396-404`) | (b) | Icon `danger.opacity(0.4)` plus a trailing x 12 px at the same alpha; no words (put them in the tooltip). Error-kind rows keep `danger` text. P1. |
| Expanded command / output | Plain **unboxed** mono at the code size (13 px), `leading-relaxed`, `secondary-label`, `max-h-64` (256), `whitespace-pre-wrap`, selectable (`TimelineWorkEntryRow.tsx:114-115`). Command blocks use `CommandOutputPanel` / `ShellCommandBlock` | A bordered box: `bg document_code`, `rounded 6`, `px 10 py 8`, Menlo 12 / 18, `max_h 240`, `ml 28` (`work_log.rs:463-540`) | (c) mostly | A box reads well in our themes; keep it. Font 12 → 13 / 20; `max_h 256`; colour `secondary`. P2. |
| Diff rendering | `@pierre/diffs`: per-line **tinted backgrounds** (addition/deletion), line numbers, file headers; diff colours themable (`index.css:2272-2300`, `DiffPanel.tsx`) | Text colour only (`work_log.rs:686-713`). This contradicts our own D9, "line backgrounds" (docs/native-chat.md D9) | (b) | New `ui::DiffView`: a gutter with old/new line numbers (mono 11, muted), `+`/`−` sign column, row fills `success.opacity(0.10)` / `danger.opacity(0.10)`, sign and text in `success`/`danger` at full ink, hunk headers as muted rows. Mono 12 / 18. **P1**. |
| File chips in rows | Read rows show the path as text (`workEntryReadOutput`); the thread-read label is a link | 20 px bordered chips, Menlo-less 12 px link colour, `rounded 5`, max 3 plus "+N more" (`work_log.rs:421-461`) | (c) | Keep: vault files are first-class here. Use radius `SM` (4) and `Type::Small`. P2. |
| Changed-files card | `mt-4` *inside the assistant message*. **Borderless** filled card, `rounded-lg` (8), `secondary` / dark `input/20`. Sticky header `px-3 py-2`, 12 px medium: "N changed files" + `+a −d` (mono, diff colours) + `ghost-muted icon-xs` expand/collapse-all + `xs` "Open diff". Tree rows `h-7` (28), dirs mono 11 px muted at 90 %, files mono 12 px at 85 % → 100 % on hover, `hover:bg-accent/60`, per-file stats mono 10 px (`ChangedFilesTree.tsx:55-133, 203-260`) | A separate row, bordered (`border 80 %`, `rounded 10`); header `px 10 py 6` on `code 60 %`, 13 px medium with an icon; rows 13 px link colour with "new"/"deleted" labels (`work_log.rs:577-667`) | (b) | Borderless fill `foreground.opacity(0.04)`, radius 8, header 12 px medium with stats and an "Open diff" ghost xs; rows 28 px, file names `MONO` 12, folders collapsible; `hover` fill. Keep vault-link colour for names (c). P1. |
| Diff panel | A right panel with the full diff per turn/file (`DiffPanel.tsx`, `DiffPanelShell.tsx`) | None. The changed-files card opens files | (a) | "Open diff" opens the turn's diff in a side pane, or a Code-applet diff view. P2 (feature). |
| Subagent rows | Subagent group cards with the account (2c59bf66c) | `subagent_rows` (`work_log.rs:340-343`) | parity-ish | Not audited in depth. |
| Compaction divider | Centred separator: two 1 px rules at `border/70`, **gap 12**, `py-1`, 12 px muted. `minimize-2` 12 px. Token counts "Compacted 140k → 32k tokens" with an arrow icon. Failed: rules `destructive/30`, text destructive, "· reason" at 80 %. **Shimmer while active** (`MessagesTimeline.tsx:1530-1579`) | Rules at 70 %, gap 6, `my 10`, 12.5 px (`work_log.rs:542-575`) | (b) minor | Gap 12, `py 4`, 12 px (`Type::Small`); failed rules `danger.opacity(0.3)`; the arrow form when counts exist; shimmer while running. P2. |
| Load earlier | Divider-style button: rules + "Load earlier turns", 12 px muted, hover → fg (`MessagesTimeline.tsx:1386-1396`) | n/a (all loaded) | — | — |

---

## 4. Composer

### 4.1 Container

| Item | T3 | Ours | Class | Change |
|---|---|---|---|---|
| Surface | **Raised glass**: `rounded-2xl` (16). Fill `card` (light) / `surface-raised` (dark: neutral-950 97 % + 3 % white) at glass opacity 80 % plus blur 12–16. A 1 px outline at **black 8 % / white 5 %**; in dark an **inset 1 px top highlight** white 3 %. Light shadow `0 1px 2px / 5 %`, dark none (`ComposerSurface.tsx:6-50`, `index.css:203-206`) | **Sunken**: `bg(surface_sunken)`, `border_1(input)`, `shadow_md`, radius 16 (`pane.rs:1313-1321`) | (b) | A raised composer reads as the primary control. Fill `pal.surface` (one step above `document`), border `foreground.opacity(0.06)`, `Elevation::rim_flush(foreground, 0.03)`. Shadow: `Elevation::Sm`'s contact line only (dark depth, no halo). Blur isn't needed: it isn't an overlay here. **P0**. |
| Focus | No border change on focus; the caret is the cue | Border → `mix(accent, input, 0.55)` (`pane.rs:1319`) | (c) | Keep a focus cue (keyboard users, multiple panes), but make it neutral: `foreground.opacity(0.14)` rather than an accent tint. Accent borders read as a glow in some themes. P2. |
| Insets | Body `px-4 pt-4 pb-2` (16 / 16 / 8); footer `px-2 pb-2` (8 / 8) (`ChatComposer.tsx:3305-3310, 3475-3482`) | Placeholder at top 12 / left 14 (`pane.rs:1303-1305`); footer `px 8 pt 4 pb 8` | (b) minor | Text inset 16 / 16 (editor padding and placeholder). P1. |
| Prompt font | 14 px (`--font-size-prompt`); line height inherits (≈ 1.5) | 14 px (note editor compact) | parity | — |
| Placeholder | "Ask anything. @ files, $ skills, / commands" (`composerPlaceholder.ts:1`), `text-placeholder`. Contextual: approval → "Send a message to decline and redirect the agent"; question → "Type your own answer, or leave this blank…" (`ChatComposer.tsx:3414-3432`) | "Ask about your notes (@ to attach one)"; question placeholder exists (`pane.rs:1303-1311`) | (b) minor | "Ask anything. @ notes, $ skills, / commands". Add the approval placeholder once approvals move inline. P2. |
| Height | Grows to content; the timeline adjusts | `clamp(48, 240)` (`pane.rs:1273`) | parity | — |

### 4.2 Toolbar row

T3 order: `[attach]` · flex · `[model picker + effort glyph] [mode / permissions] [overflow ⋯]` · `[context meter] [send]`. The controls are **right-aligned next to Send** (`ChatComposer.tsx:3476-3500`, `ComposerControlsBar.tsx:288-321`).

Ours: `[@] [📎] [model ▾] [traits ▾] [permission]` · flex · `[compact] [limit] [meter] [send]` (`pane.rs:1325-1355`).

| Item | T3 | Ours | Class | Change |
|---|---|---|---|---|
| Control style | `ComposerControl sm`: h 28, `px-2`, gap 6, **14 px medium at 80 % fg**, icons 16 muted, `rounded-(--control-radius)` 8, hover `bg-accent` + fg 100 %, pressed `bg-accent`, **active scale 0.97**, disabled opacity 0.64, an inset focus ring. `xs`: h 24, 12 px normal, icons 14 (`ComposerControl.tsx:10-21`) | 28 px, **12 px muted**, `rounded 7`, hover fill only, no focus, press or disabled state | (b) | New `ui::ComposerControl` (Size::Md: 28 / 14 medium / 16 icon; Size::Sm: 24 / 12 / 14), built on `Button`'s states. Use it for the model, traits, permission and attach controls. **P0**. |
| Model trigger | Provider logo 16, model name, then an **effort glyph**: 1–7 vertical bars, 14 px tall, filled up to the level, baseline-aligned; "Max" or "Ultrathink" named instead (`EffortGlyph.tsx`, `ComposerControlsBar.tsx:236-238`). The effort column and permissions live **inside the model picker** (`effortColumn`, `footer`) | Separate model trigger (14 px logo, 12 px label, chevron) and traits trigger ("High · Fast" text, zap icon) (`model_picker.rs:31-71`) | (b) | Add `ui::EffortBars { count, filled }` (2 px bars, 2 px gaps, heights stepping to 14). Append it to the model trigger; move the traits rows into the picker as a right column (or keep the menu but drop the separate text trigger). Saves about 100 px of toolbar in narrow panes. P1. |
| Permission chip | Shown only when it differs from the default (`emphasized={!accessMatchesDefault}`) | Same rule, own styling (`keys.rs:249-285`) | (c) logic / (b) style | Style via `ComposerControl`. P1. |
| Attach | One `+`/paperclip control at the far left (`composerAttachButton`, `me-2`) | `@` and paperclip, 28 px squares | (c) | Keep `@` (vault-first). Style via `ComposerControl` (icon-only 28). P1. |
| Send button | **32 px circle**, `bg-message-action` (primary), `inset-shadow-control-highlight` (1 px white 16 % top), `shadow-xs`. Hover → `message-action-hover` and **scale 1.05**; active: pressed inset and no shadow. Arrow-up custom 14 px, stroke 1.8. **Disabled: `bg-foreground/12`, icon muted** (not just faded). Busy: spinner. While running: icon **CornerUpRight** (steer) or **ListPlus** (queue, ⌘ held), tooltip "Click to steer, ⌘-click to queue" (`ComposerPrimaryActions.tsx:303-345`) | 30 px circle, `bg(accent)`, arrow 16, disabled = **opacity 0.35**, no hover or press, arrow even while running (`queue.rs:177-189`) | (b) | 32 px; fill `pal.primary`, ink `primary_foreground`; `rim_flush(white, 0.16)`; hover `primary_hover`; pressed: drop the shadow and add a dark inner top line (as `ui::Button` filled). Disabled `foreground.opacity(0.12)` fill + `muted_foreground` icon. While busy with text: `corner-up-right` (queue mode → `list-plus`). Tooltip always. Note T3's **coloured** shadow (`shadow-message-action/24`) is a tinted glow: **don't copy it**; use a black contact shadow. **P0**. |
| Stop button | 32 px circle `destructive/90`, white 12 px rounded square (rx 1.5); hover full destructive; tooltip "Interrupt" (`:127-150`) | 30 px `mix(danger, doc, 0.85)` with a `document`-coloured 10 px square, no tooltip (`queue.rs:190-197`) | (b) | 32 px, `danger` fill (opacity 0.9 → 1 on hover), white 12 px square with radius 2, tooltip "Stop (⌘.)". P0. |
| Context meter / compact chip | Meter in the primary actions; a Compact chip with token count, `h-7 rounded-(--control-radius) px-2 14 px medium` (`ComposerPrimaryActions.tsx:358-380`) | `render_compact_choice`, `render_meter` | (c) parity | Restyle with `ComposerControl`. P2. |

### 4.3 Chips, attachments, menus

| Item | T3 | Ours | Class | Change |
|---|---|---|---|---|
| Inline context chips | **Pill-less** inline chips: medium weight, ink in a per-kind accent (file, mention, skill, thread, pdf…), a 1 em icon, radius 4 only for focus; unresolved = currentColor, invalid = destructive (`ContextChip.tsx:8-50`; d46463140 "image chips drop the pill") | Bordered pill: 0.86 em, padding 0.22 / 0.5 em, 1 px border, radius 6, a text badge in the link colour, scope muted (`NE/editor/layout.rs:53-95`) | (b) | Lighter chips read as text and don't break line rhythm. Drop the border and fill; ink the label with a kind colour (`ui::kind colours`, design-system "Kind colours"); replace the text badge with a 1 em kind icon. Keep the hover tooltip and preview. P1 (touches notes' chips too: gate on chat metrics, or ask Macklin). |
| Composer attachment strip | Media row above the text in the body; image thumbnails with a remove button; files as a list (`ComposerAttachmentStrip.tsx`) | `draft_strip` `px 12 pt 10`, gap 8 (`context.rs:771-…`) | (c) ≈ | Align the strip's inset to the 16 px body inset. P2. |
| `@` / `$` / `/` menu | A drawer on the composer's top edge using the **banner surface** (glass + outline, inset 22 px, tucked 16 px under); `max-h-72` (288); items `rounded-lg`; label 12 px medium (max 45 %) + 12 px secondary description; icons 16; empty state `px-5 pt-3.5 pb-7` 12 px (`ComposerCommandMenu.tsx:120-160, 205-245`) | Same drawer idea: `left/right 14`, `rounded_t 12`, `bg(surface)`, `shadow_lg`, header with ↑↓ ↵ keys, rows 32 px, 13 px name + 12 px detail, max 264 (`context.rs:837-930`) | (b) minor | Build it from `ui::Banner`'s surface (`banner_colors(Neutral)`, `OVERLAP`, inset 16 or 22, radius 16) so it matches the approval and question drawers. Max 288; rows `radius::LG`. The key hints are (c). P1 (ties to §0.2). |
| Settings menu (traits / permissions) | `MenuPopup` with the glass material, 28 px rows (our `MenuRow` metrics match T3) | Hand-built 280 px panel, 6 px-padded rows, 11 px semibold headings (`pane.rs:1205-1257`) | (b) | Rebuild with `ui::floating_surface` + `ui::MenuRow` (checked) + group labels at 11 / 500. **P0** (§0.2). |

### 4.4 Queue rows

T3 (`QueuedRunsControl.tsx:443-531`):
- An unfilled **dashed** bubble: `rounded-2xl`, 1 px dashed `muted-foreground/40` (editing: `primary/60`), 14 px muted, `px-3 py-2`, `max-w-80%`.
- Thumbnails 32 px, `rounded-md`.
- Action row 12 px muted; the timestamp fades in (200 ms).

Ours (`CH/pane/status.rs:240-300`) is the same shape: `px 12 py 8`, dashed 45 %, 14 / 21, text at 72 %, actions `Type::Caption` (11).

**(c) parity.** Raise the actions to 12 px (`Type::Small`) and add the fade. P2.

### 4.5 Narrow layout

- T3 measures the footer and progressively turns controls icon-only, then moves them into an overflow `⋯` menu (`useRestingComposerControlsLayout`, `CompactComposerControlsMenu.tsx`).
- Below `sm` it switches to `xs` controls (24 px / 12 px).
- Ours lets the left group `min_w_0` truncate; the model label caps at 140 px.
- **(b)**, P1: at a pane width under about 480 px, use `ComposerControl::Sm` (24 / 12). Under about 400 px, show the model trigger as icon + effort bars only (label hidden), and move permissions and compact into an overflow ghost `ellipsis` menu.

---

## 5. Approvals, questions, banners, compaction, timeline foot

| Item | T3 | Ours | Class | Change |
|---|---|---|---|---|
| Approvals | **Inline in the timeline**, on the pending tool's work row (1f8530ec3). Icon by kind (terminal, square-pen, eye, wrench, hammer) in a 24 px slot. The label is the **command in mono 12 / 20**, foreground, max-h 160, scrollable, selectable. Below, at `ms-7.5`, 12 px: app name, reason (muted), then `shield 12 px` "**Waiting for approval**" in warning · **inline text buttons** "Approve" (default tone) "Decline" (muted) · "More" menu for extra decisions; warnings get a triangle icon and a tooltip. A "Why am I being asked?" popover for full-access overrides. The composer placeholder becomes "Send a message to decline and redirect the agent" (`TimelinePendingApprovalRow.tsx:34-127`, `ComposerPendingApprovalActions.tsx:33-140`) | A spacious **warning banner on the composer**: shield 16, a "Command approval" warning label, the message, the command in mono 12 / 17 (max 160), files list, reason, "Why am I being asked this?" with an underline tooltip; xsmall buttons primary / outline (`pane.rs:1116-1203`) | (b) | The approval belongs to the step that asked; the composer stays free and the transcript records the decision in place. Render the running step's row as T3's approval row (needs `ui::InlineButton`: text-only, 12 px, underline on hover, tones default/muted). Keep a compact warning banner on the composer only as a pointer ("Waiting for approval · Show") when the row is scrolled out of view. Our "1/3" count and file list: keep, (c). **P1**. |
| Questions | Collapsible banner row: header muted + collapsed question in secondary, "1/3" count, chevron, dismiss. Body `ps-6 pe-4`: question as Markdown at 85 %. Options: `py-1.5 ps-2 gap-2.5 rounded-md`, radio 16 (primary dot) or checkbox, label 14 medium, description 11 secondary, `Kbd` 1–9 in a 24 px column; unselected 70 % fg + hover `muted/30`; 150 ms transitions (`ComposerPendingUserInputPanel.tsx:202-330`) | Same structure with `ui::ChoiceRow` (shortcut, description) (`CH/pane/questions.rs:263-318`) | (c) parity | — |
| Composer banners (usage limit, errors, provider, closed, cite, tab request) | Attached drawer: inset `1.375rem` (22) per side, tucked 16 px under, `rounded-t-2xl`, 12 / 16 text. Icon column 28 (24 at sm), icon 12. Glass surface; warning/error tint **8 %** with outline 28 % / 32 % (`ComposerBanner.tsx:12-33, 40-145`) | `ui::Banner` ports it: inset 16, overlap 16, radius 16, `Type::Small`, icon column 28, warning **12 %** / danger **13 %** mix with 36 % / 48 % edges (`UI/components/banner.rs:28-30, 188-196, 200-270`) | (c) ≈ / (b) tint | Tint 12–13 % reads heavier than T3's 8 % next to a raised composer. Consider 8 % fill and 30 % edge. Inset 22 if the composer gets T3's 16 px radius and raised look. Theme-checked in design-system pass 2, so keep unless a judge flags it. P2. |
| Error banner | `ThreadErrorBanner` | Danger banner, 12 px icon, `py 3` (`pane.rs:1441-1458`) | parity | — |
| Rate / usage limit | `UsageLimitRecoveryBanner`, `ComposerUsageLimits` | `render_usage_banner`, `render_limit_banner` | not audited in depth | — |
| Timeline foot (ThreadNow) | Lines: `px-1 pb-2`, **12 px muted**, gap 6, icons 14; description at 60 %; actions as inline buttons, gap 10; **fade in** (`starting:opacity-0`, 150 ms) (`ThreadNow.tsx:18-25`) | `Type::Small` (12), icons 13–14, title at 85 % (`status.rs:160-195`) | (c) parity | Add the 150 ms fade-in. P2. |

---

## 6. Sidebar / chat list (`CH/pane/chat_list.rs`)

Ours is a deliberate port of T3's `SidebarThreadRow` at 3b95e7831, and it holds up:
- 78 px cards with `px 10 py 8` and `rounded 8`;
- meta line h 20, title 14 medium, preview 12 muted;
- slim settled rows 36 px;
- row fills fg 8 % hover / 11 % active, the same as T3's dark `--sidebar-row-hover/active` (`T3/index.css:1270-1272`);
- status icons circle-dashed, circle-dot-dashed, shield-question, circle-alert and circle-check, as `TOP_STATUS_ICONS` (`SidebarThreadRow.tsx:519-528`);
- drag verbs with a primary/40 border on primary/10, as `:999`.

Differences:

| Item | T3 | Ours | Class | Change |
|---|---|---|---|---|
| Status icon size | `size-4` (16) in cards (`:1511`), 12 px in folder rows | 14 (`chat_list.rs:875`) | (b) minor | 16. P2. |
| Status → hover actions | The status label **fades** out (`opacity-0`, absolute) and Settle (12 px muted `check` 14 + "Settle", `px-1.5`, hover → fg) fades in, in place (`:1453-1575`) | A swap without motion; Settle is `ui::Button ghost xsmall` (`chat_list.rs:921-936`) | (b) minor | 120 ms cross-fade (`motion::FAST`). Settle as a text-ink ghost (muted → fg) without a fill. P2. |
| Working status | "Working 1m 20s", info colour; the icon could pulse (`status-pulse`) | "Working 1m 20s", `pal.info`, static | (a) minor | Apply `ui::Pulse` (stepped opacity 1 → 0.5 over 2 s) to the working icon. P2. |
| Unread "Done" | Only for unread completed runs | Same (`chat_list.rs:213-215`) | parity | — |
| Receding rows | Settled or background rows recede: titles at 75 % + normal weight; working-but-receding at opacity 70 % until hover (`:953-968, 1028-1036`) | Settled rows muted until hover (`chat_list.rs:1047`) | parity | — |
| Draft indicator | Rows with an unsent draft: warning 4 % tint + square-pen 12 px warning (`:437-438`) | None | (a) | `warning.opacity(0.04)` fill, hover 0.08, and a `square-pen` 12 px in `warning` before the title. P2. |
| Search box | (Command palette; no inline search) | 32 px search field at the top (`chat_list.rs:761-770`) | (c) | Keep. |
| Project / group headers | Project folders, pinned project groups | Pinned / Chats / Settled sections | (c) | Vault app: one project. |

---

## 7. Model picker, menus, agents panel, details card

| Item | T3 | Ours | Class | Change |
|---|---|---|---|---|
| Picker size and structure | 360 wide, max 346 tall; a 44 px provider rail (`bg-muted/30`) with favourites star 20 px, a 3 px primary indicator bar sliding over 200 ms, and separators; the list area `bg-muted/40` with a search input; row separators (`ModelPickerContent.tsx:913-920`, `ModelPickerSidebar.tsx:72-122`) | 360 × 346, 44 px rail, search row 38 px (`model_picker.rs:499-531, 612-625`) | (c) structure | — |
| Picker surface | `PopoverPopup`, glass | `bg(surface)`, `rounded 10`, `shadow_lg`, border | (b) | `ui::floating_surface` (radius `LG` 8 or `XL` 12, `Elevation::Md`). **P0**. |
| Model rows | **One line**: logo 16 · name 14 normal, `leading-snug` · check 14 if selected · sub-provider 12 muted at 70 % · "NEW" 10 px badge; same shape in every tab (`ModelListRow.tsx:43-95`) | Two lines: 12.5 medium name + 11.5 muted "Provider · Default" with an 11 px logo; check; star (`model_picker.rs:560-605`) | (b) | One 32 px row: logo 16 + name `Type::Large` (14) normal + "Default" as a 12 px muted suffix + check 14 + star on hover. This fits more models in 346 px. P1. |
| Effort column | Inside the picker (`effortColumn`): effort levels with a check, "Default" flush right (15fe28327) | A separate traits menu (`pane.rs:1205-1257`) | (b) | §4.2. P1. |
| Details card | `dropdown-glass`, `rounded-2xl` (16), scroll fade; rows `h-8` (32), `rounded-lg`, 13 px medium at 80 %, icons 16 muted, hover white 8 %; meta actions `h-6 px-1.5` 12 px medium muted (`ThreadDetailsCard.tsx:116-125`, `threadDetailsPanelStyles.ts:1-45`) | `floating_surface`, w 304, `rounded 18`, rows 32 px, 13 px medium at 85 %, `floating_hover` (`CH/pane/agents.rs:380-420`) | (c) parity | Radius 16 (`XL` + 4). P2. |
| Subagent bar (read-only child chat) | `ProviderSubagentBar` | `render_subagent_bar`: pill, `rounded 24`, `min_h 48` (`agents.rs:510-520`) | not audited in depth | — |

---

## 8. Motion inventory and the ui-crate primitives it needs

| T3 motion | Where | Ours | Needed |
|---|---|---|---|
| `live-tool-shine` text sweep, 2.2 s, steps(30), paused offscreen | Live tool labels | none | **`ui::Shimmer`**: wraps a text element and paints a moving gradient (transparent → `foreground` → transparent, 72 px wide) clipped to the glyphs. In gpui: paint the text twice, the second time masked by an animated content mask; or `with_animation` + a highlight run. It needs `motion::scale()` and a reduced-motion check. |
| `live-activity-focus` sweep | "Thinking", "Compacting", worktree setup | none | The same primitive (mode: highlight overlay). |
| Streamed block fade, 600 ms ease-out | New Markdown blocks while streaming | none | Per-line `first_painted: Instant` in `MessageDoc`; text alpha = ease(t / 600 ms). |
| Hover-reveal fades, 200 ms | Message actions, assistant meta, queue timestamps, row timestamps | snap | **`ui::Reveal`** (or `StyledExt::reveal_on_group_hover(group, motion::NORMAL)`): an opacity tween driven by hover state. gpui's `group_hover` is static, so it needs a small animation state per row. Mind the hover-performance rules: `notify_visual` and no refresh. |
| Chevron rotate 90°, 200 ms | Work rows | icon swap | `Icon::rotate(angle)` with an animation; or keep the swap, (c). P2. |
| Status pulse (opacity 1 ↔ 0.5, 2 s, stepped) | Working indicators | none | **`ui::Pulse`** (stepped, so few frames). |
| Spinner | Busy send, background setup chip | `ui::Spinner` exists but the chat doesn't use it | Use it. |
| Draft hero → docked composer | First send | none | A layout transition helper (animate offset over `motion::SLOW`). |
| Popover fade-out in place (09ac55639) | Menus | ui menus | Check `ui::menu` closes with a fade, not a jump. |
| Send hover scale 1.05 / active 0.97 | Send, composer controls | none | `ui::Button` press scale (optional; gpui transforms are limited, so a 1 px inset shadow change may do). |

---

## 9. Prioritised changes

November 4, 2026: the first wave is done, then P1 12–15 and 20 and most of P2 in a second (docs/native-chat.md → "wave 2"; not done: the settle cross-fade and draft tint, queue actions at 12 px, the compaction arrow, banner tints, the 288 px group cap) (branch `chat-parity-visuals`; docs/native-chat.md → "The chat's look against T3 Code"). `ui::Reveal` is a style (hidden until the row is hovered) without a fade: a fade needs the row's hover at draw time, which the hover rules forbid.

### P0: parity blockers (visible on every chat)

1. **Floating material** for the model picker, the settings/permissions menu and the `@` drawer. Use `ui::floating_surface` / `ui::Panel` + `ui::MenuRow` (`CH/model_picker.rs:612-625`, `CH/pane.rs:1205-1257`, `CH/pane/context.rs:897-912`). *No new component.* **Done November 4, 2026.**
2. **Chat Markdown rhythm and headings**: **Done November 4, 2026.**
   - block margins 10.4;
   - headings 20 / 18 / 16 / 14 at line height 1.3, margins 20 / 8;
   - h5 and h6 no smaller than body.

   *Needs:* a `Metrics.rhythm` (or `chat: bool`) switch in `NE/editor/reading.rs:77-106` and `NE/editor/layout.rs:649-661`.
3. **Code blocks**: **Done November 4, 2026.**
   - one rounded (8) block background instead of square per-line fills;
   - padding 12 / 14;
   - code 13 / 18;
   - an always-visible header with a mono 11 px language label and ghost xs Wrap and Copy.

   (`NE/editor/view.rs:4369-4374`, `NE/editor/layout.rs:676-678, 715`, `CH/pane/block_actions.rs`.) *Needs:* block-level chrome painting in `message_markdown`.
4. **One lane**: 736 max for timeline, composer, foot and banners; gutters 12 below 640 px and 48 from 640 up (`CH/pane.rs:937, 1418-1419, 1577`). **Done November 4, 2026.**
5. **Composer surface raised, not sunken**: `surface` fill, `foreground` 6 % outline, a 3 % top rim, no tinted focus border (`CH/pane.rs:1313-1321`). **Done November 4, 2026.**
6. **`ui::ComposerControl`** (new): 28 / 14 medium / 16 icon and 24 / 12 / 14 sizes, with hover, pressed, focus-ring and disabled states. Replace the hand-built model, traits, permission and attach triggers. **Done November 4, 2026.**
7. **Send and Stop**: **Done November 4, 2026.**
   - send 32 px primary with the rim; a neutral disabled state (`foreground` 12 % fill + muted icon); steer and queue icons while running; tooltips;
   - stop 32 px danger with a white 12 px square;
   - black contact shadow only (`CH/pane/queue.rs:175-199`).
8. **Running step**: replace the static `loader-circle` with `ui::Spinner`, as a stopgap until `ui::Shimmer` exists (`CH/pane/work_log.rs:379`). **Done November 4, 2026 (a Spinner in the icon slot and a Shimmer on the title).**

### P1: structure and states

9. **`ui::Shimmer`** (new). Apply it to live tool labels, a new live "Thinking" row, "Compacting for…" and the compaction divider. **Done November 4, 2026.**
10. **Work log rows** at T3's metrics: 24 px min, 14 px, a 24 px icon slot with 16 px icons, gap 6, a reserved chevron slot, faded-red failed icon with an `x`, a hover timestamp. **Done November 4, 2026 (no hover timestamp yet).**
11. **Tool-group summaries** ("Read 5 files and ran 2 commands"), with icons eye, square-pen, terminal, globe, search, hammer. The expanded list is capped at 288 px with fades (`chat_model::timeline` + `work_log.rs:305-336`). **Done November 4, 2026 (the opened list isn't capped at 288 px: find scrolls inside steps).**
12. **Approvals inline** on the step row. *Needs:* a new `ui::InlineButton` (text button, tones default and muted). Keep a slim composer pointer banner. **Done November 4, 2026.**
13. **`ui::DiffView`** (new): tinted line backgrounds, a line-number gutter, a sign column (`work_log.rs:686-713`; our own D9 asks for it). **Done November 4, 2026.**
14. **Changed-files card**: borderless filled, radius 8, 12 px header with stats and "Open diff", 28 px mono rows, collapsible folders. **Done November 4, 2026 (Open diff opens a read-only dialog).**
15. **User message**: **Done November 4, 2026 (a collage shows four pictures at most).**
    - padding 12, max 80 %;
    - media above the bubble (lone image h 192 / collage 320), on a new `ui::MediaGrid`;
    - long-message collapse at 176 px with a fade and "Show full message";
    - actions in `Type::Small` with a pencil icon and a 200 ms reveal. The reveal needs a new `ui::Reveal`.
16. **Row spacing table**: 16 / 8 / 6 / 4 by row kind. **Done November 4, 2026.**
17. **Streaming fade-in** of new lines over 600 ms. **Done November 4, 2026.**
18. **Reasoning rows** show the thought's first line; "Thinking" / "Thought (×N)". **Done November 4, 2026.**
19. **Tables in chat**: separators only, no header fill, flush outer columns, 7 / 12 cell padding, copy under the table (`NE/editor/blocks.rs`). **Done November 4, 2026.**
20. **Model picker rows** on one line at 14 px; **effort bars** in the model trigger, with the traits folded into the picker. *Needs:* a new `ui::EffortBars`. **Done November 4, 2026.**
21. **Narrow composer**: `ComposerControl::Sm` under about 480 px, icon-only plus an overflow menu under about 400 px. **Done November 4, 2026 (icon-only model and permission under 400 px; no overflow menu).**
22. **Empty chat**: a centred composer under a 24 px normal-weight headline; animate it down on first send. **Done November 4, 2026.**
23. **Drop overlay**: a pane-wide dashed frame and pill; on the composer, a hover fill plus a primary ring. **Done November 4, 2026.**
24. **Context chips** pill-less, with kind-coloured ink and a 1 em icon. This may need Macklin's call: it touches notes' chips.

### P2: polish

25. Hover-reveal fades everywhere, via `ui::Reveal`.
26. Status pulses, via a new `ui::Pulse`.
27. Header title as a 14 px medium menu button with a hover chevron.
28. A top fade under the header, via a new `ui::ScrollFade`.
29. Small fixes:
    - "Working" and fold rows at 14 px, with the fold timestamp;
    - compaction divider gap 12, py 4, 12 px, arrow form;
    - foot fade-in;
    - queue actions at 12 px.
30. Prose details:
    - prose at 90 % foreground;
    - line height 22.75;
    - inline code bg `foreground` 10 %;
    - blockquote bar at text 35 %;
    - hr in muted;
    - dotted underline on link hover.
31. Chat list details:
    - status icons 16;
    - Settle cross-fade;
    - draft-row tint;
    - working pulse.
32. Banner tints at 8 % / 30 % (only if judged heavy); details-card radius 16.
33. A chat-width setting (Comfortable / Wide / Full); a diff side panel for "Open diff"; file cards for file-only messages, via a new `ui::FileCard`.

### Components to add to or expand in `native/crates/ui` (gallery and tests each)

| Component | Status | Used by |
|---|---|---|
| `ComposerControl` | new | P0 #6 |
| `Shimmer` | new | P1 #9 |
| `InlineButton` | new | P1 #12 |
| `DiffView` | new | P1 #13 |
| `EffortBars` | new | P1 #20 |
| `MediaGrid` | new | P1 #15 |
| `Reveal` (group-hover opacity tween) | new | P1 #15, P2 #25 |
| `Pulse` | new | P2 #26 |
| `ScrollFade` | new | P2 #28 |
| `FileCard` | new | P2 #33 |
| `Button` press scale | optional expansion | — |

Already sufficient: `Spinner`, `Banner` (tint tweak only), `floating_surface` / `Panel`, `MenuRow`, `ChoiceRow`, `Kbd`, `Tip`.
