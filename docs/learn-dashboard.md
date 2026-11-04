# Learn: the lesson dashboard and reading explainers

**Superseded in part, November 2, 2026:** the lesson dashboard below is replaced by the course page ([learn.md → A lesson's course page](learn.md)). The explainer page and reading progress sections still hold.

Requested by Macklin on October 30, 2026 (quoted in [product-design.md](product-design.md), "Learn: a reader's explainers and the lesson dashboard"). He asked for two things:

- explainers that read like a good ebook or article reader: reading settings, an outline, and a progress bar at the foot;
- a redone main page: lessons, then for the selected lesson its progress, its explainers with their reading progress, and its memory items.

This note records the design as built. Defaults he hasn't confirmed are listed at the end.

## Principles

- **It's a reader, then a tool.** The explainer page stays the main thing on screen. The outline, settings and progress bar are quiet, and the outline and settings are hidden until asked for.
- **Same as the ebook reader.** The settings use the same controls (the `A A` size stepper, segmented choices, font tiles, Reset). The foot has the same thin track, with the section on the left and "42% · 6 min left" on the right. Minutes come from the same reading speed.
- **One next step.** The dashboard puts a single primary action at the top (Continue reading, Take quiz, Start review) and lists everything else below it, quietly.
- **The graph stays.** It is called the lesson's *map*: a button on the dashboard opens the full-pane graph, unchanged, and its back arrow returns to the dashboard.

## The explainer page

```
┌ ←  Apply the chain rule …                         [≡ Outline] [Aa] [Open in browser] ┐
│┌ Contents ──────┐                                                                    │
││ 1 The rule     │          (the page, as before, in the reading column)              │
││   Why it works │                                                                    │
││ 2 Local deriv… │← current                                                           │
││ 3 Upstream     │                                                                    │
│└────────────────┘                                                                    │
│ ───────────────────────────────■■■■■■■■■■■■■■■■────────────────────────────────────── │
│ 2 · Local derivatives                                               42% · 6 min left │
└──────────────────────────────────────────────────────────────────────────────────────┘
```

### Reading settings (the `Aa` popover)

- **Text size:** 14–24 px for the prose, 17 by default (the house style's 18 px serif, in the note font). Everything else on the page scales by the same factor: headings, cards, tables, code, captions and controls' text. The text in figure drawings doesn't: drawings keep their own scale, fitted to the column.
- **Line spacing:** Tight 1.5, Normal 1.7 (the house style), Loose 1.9, as multiples of the prose size.
- **Width:** Narrow 600, Medium 720 (the house style), Wide 840 pt for the prose column. Figures and columns get 180 pt more than the prose, as the page's 900 does today.
- **Font:** Note font (the vault's note font, the default), Charter, Iowan or Sans (the interface font). Only prose changes; headings, cards and figures stay in the interface font, as the house style has them.
- **Where they live:** one setting for the whole app per vault, as the ebook reader's preferences are: `learn-reading.json` in the support folder, never the vault. Explainers in one lesson are written to one style, so a per-explainer size would only drift. A change applies at once and the page keeps the passage on screen (the scroll keeps its fraction).
- The popover takes all input while open (clicks and scrolls never reach the page). A click outside it, or Escape, closes it.

### The outline

- **Hidden by default.** The bar's Outline button (`list-tree`) shows it; it stays open for the rest of the session as the reader goes from explainer to explainer, and closes again on restart.
- **Where:** a 248 pt column on the left of the page, in panes 980 pt or wider, and the page moves over. Narrower, it floats over the page's left edge, taking all input, and closes once a heading is chosen.
- **What it lists:** the page's title, then the numbered sections (level 1, with their numbers), their `h3` subheads (level 2, indented), and `h4`s (level 3, indented further, in the muted colour). Headings inside figures, cards, asides and folded sections aren't listed, since they aren't part of the page's outline.
- **The current section** is the last heading above the reading line (see below). It shows in the foreground colour, semibold, with a small accent dot. Sections already passed are in the ordinary text colour and those ahead are muted. The current one scrolls into view in a long outline.
- **A click** scrolls the heading to 16 pt below the top, as `#id` references do.

### The progress bar at the foot

- **The reading line.** Progress is by scroll, measured at a line that moves down the window as the page scrolls. At the top of the page it is the window's top; at the end it is the window's bottom. So the page reads 0% before any scrolling and 100% exactly at the end, and a page shorter than the window reads 100%.
- **Percent:** where the reading line is in the page.
- **Minutes left:** the reading time below the reading line. Each outline entry's time is its content's words at 200 a minute, plus 20 s per figure, 6 s per display formula and code at 100 words a minute. Time runs evenly from one heading down to the next. The ebook reader reads 1,600 bytes of XHTML a minute (foliate's rate); for running text that is about 200 words. Shown with the reader's wording: "Less than a minute", "6 min", "1 h 5 min".
- **The line:** the current section ("2 · Local derivatives") on the left; "42% · 6 min left" on the right; above them the thin track, filled to the percent. A click or drag on the track scrolls the page there, as the ebook reader's scrubber turns to a place.

### Reading position and progress, kept

Kept in the support folder's `learn-explainers.json`, beside the checklist ticks, under `reading`:

```json
{ "y": 2412.0, "max": 6180.0, "furthest": 0.64, "seconds": 410, "estimate": 840,
  "first": 1793400000000, "last": 1793403000000, "read": false }
```

- **Restoring the position:** reopening an explainer scrolls back to where it was left, once the page is laid out. If the page's height hasn't changed it goes to the same `y`; otherwise to the same fraction (a new text size, or an edited page).
- **When it's saved:** a second after scrolling stops, and on leaving the page.
- **Furthest** is the furthest the reading line has reached. Scrolling back up doesn't lower it.
- **Seconds** counts time actually on the page: time between scrolls, pointer moves and clicks, with any gap over 3 minutes dropped.
- **Read:** the end was reached (furthest 98% or more) and at least a third of the estimated time was spent on the page. It stays read once set. Reaching the end faster is **Skimmed**.
- **Statuses:** Not started, Reading (with its percent), Skimmed, Read.

## The Learn main page

The lesson list stays on the left, as the chat's list does: Today, then the lessons, docked at 760 pt and wider, else in a drawer. A lesson in the list now opens its **dashboard**, not the graph. Learn opens on the lesson used last (kept per vault in `learn-reading.json`), else Today.

```
┌ Learn        + ┐┌──────────────────────────────────────────────────────────────────┐
│ Today       3  ││ Backpropagation in micrograd                [Map] [Tutor] [Note] │
│ LESSONS        ││ Understand how micrograd computes gradients…            (goal)    │
│ ● Micrograd    ││ ▕██████████▓▓▓▓▓░░░░░░░░░░░░▏ 4 of 11 mastered · 3 learning · …  │
│                ││                                                                  │
│                ││ ┌──────────────────────────────────────────────────────────────┐ │
│                ││ │ Apply the chain rule as local derivative times upstream…     │ │
│                ││ │ Reading the explainer · 42% · 6 min left [Continue reading]  │ │
│                ││ └──────────────────────────────────────────────────────────────┘ │
│                ││                                                                  │
│                ││ Skills                                                           │
│                ││   Working on    Apply the chain rule…        62% · 2 more to go   │
│                ││   Last worked   Local derivatives of + and ×  2 h ago · quiz 75%  │
│                ││   Next          Topological order            after Apply the…    │
│                ││                                                                  │
│                ││ Explainers                     3 of 8 read · 41 min to go  ‹ 1/2 ›│
│                ││   Apply the chain rule…  ▕████░░░░▏  42% · 6 min left             │
│                ││   Local derivatives…     ✓ Read                                   │
│                ││   …  (five a page)                                               │
│                ││                                                                  │
│                ││ Memory                                       [▶ Review 5]        │
│                ││   5 to recall today (3 due, 2 new) · 12 more this week ·         │
│                ││   4 of 9 mastered                                                │
│                ││   Missed last time   ‹the derivative of tanh›  ‹…›               │
└────────────────┘└──────────────────────────────────────────────────────────────────┘
```

- **One column**, 760 pt at most, centred in the page. Sections are separated by space and a plain heading, not boxed in cards; the only card is the next step.
- **The header:** the lesson's title, its goal (two lines at most), and one stacked bar of its atoms: mastered (success colour), learning (accent), and not started (the accent, faint). The counts sit beside it in words. On the right: **Map** (the graph), **Tutor** (the lesson's chat in a Tutor pane beside Learn) and the lesson's note.
- **Next step** (one card, the page's only primary button), for the skill being worked on:
  - its explainer started but not read: *Continue reading* (percent and minutes left);
  - a quiz on it waiting: *Take quiz* (or *Continue quiz*);
  - its explainer not started: *Read the explainer* (its minutes);
  - waiting for grades: *Waiting for grades*, no button;
  - due with no quiz: *Needs a new quiz*, with Ask the tutor.

  With no skill left to work on, it offers the memory review if one is due, else "Every skill is mastered" or, for a lesson with no atoms, "The tutor is still making this lesson" with Open the tutor.
- **Skills:**
  - *Working on*: the first skill in the lesson's order not yet passed; failing that, the first not mastered. It shows its mastery and how many more questions it needs.
  - *Last worked on*: the skill with the latest activity: a test on it, or reading its explainer. It shows when, and its last result or how far its explainer was read.
  - *Next*: the skill after the current one in order, with what it waits for.

  A row opens the skill's card on the map.
- **Explainers:** the lesson's skills' explainers, in the lesson's order, then any other explainer in its `Content` folder.
  - **A row:** the title, a thin progress bar, and the status: "42% · 6 min left", "Read", "Skimmed" or "12 min" for one not started. The one being worked on is marked.
  - **Pages:** five a page, with the shared `ui::Pager` ("1–5 of 8") when there are more. It opens on the page holding the current explainer.
  - **A click** opens the explainer where it was left.
  - **The heading line** says how many are read and the minutes left across them.
- **Memory:**
  - **Review N**: the same count and action as the map's bar.
  - **A summary line:** due today (due and new), how many come back in the next 7 days, how many are mastered.
  - **Missed last time:** up to five memories whose last recall was a miss, as chips that start a recall of that memory.
  - **Empty:** "No memories yet" or "Nothing to recall today; the next comes back in 2 d."
- **Empty and loading states:**
  - Loading, the page shows nothing until the first scan, as Today does.
  - A lesson with no atoms shows its header, then a note that the tutor is making it, with Open the tutor.
  - With no explainers, the Explainers heading says "None yet" and nothing more.

## Code

- **`learn::explainer::reading`** (no gpui): the outline (`outline(&Doc)`), each entry's reading seconds, the total, and minutes left at a reading position.
- **`learn::library`:**
  - `LessonData::current_skill`, `next_skill_after` and `last_skill` (given reading times);
  - `memory_summary`.
- **`app/src/reading.rs`:** what the ebook reader and explainers share: `duration` ("6 min") and the progress track.
- **`app/src/learn/explainer/reading.rs`:**
  - the settings, and their store and popover;
  - the outline panel;
  - the foot's bar;
  - the reading position and progress record.
- **`app/src/learn/dashboard.rs`:** the dashboard (`Page::Dashboard`).

## To confirm with Macklin

- Settings are one for the app (per vault), not per explainer.
- "Read" needs the end reached and a third of the estimated time spent; otherwise it's "Skimmed".
- The outline stays open for the session once shown, and is hidden again after a restart.
- The graph is reached from the dashboard's Map button, not shown on the dashboard itself.
- Tutor on the dashboard opens the Tutor pane beside Learn; the popup is still on the map's bar.
