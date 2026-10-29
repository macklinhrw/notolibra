# Riced launchers and search palettes: visual reference for the ⌘K launcher

Researched October 22, 2026 (all sources retrieved that day). This is visual research for HTML mockups of the unified launcher, which covers notes, blocks, applets, commands, web history and bookmarks, open tabs, and AI chat. No code or artwork is imported. Linux entries were described from their published preview images, which were downloaded to a temporary folder and viewed; nothing was kept in the repo. Non-Linux entries come from vendor documentation, press coverage and general product knowledge, and are marked as such. Reddit blocks automated access, so no individual r/unixporn post was retrievable. The Hyprland ricing competitions, which have published winners, stand in for "contest winners".

## 1. Rofi theme collections

### adi1090x/rofi
[github.com/adi1090x/rofi](https://github.com/adi1090x/rofi), about 8.8k stars, GPL-3.0. It has 7 launcher types (75 styles), 6 power-menu types (35 styles), 9 applets, and 15 colour schemes. Types 5–7 use colours sampled from their artwork. The styles look like this:

- **Type 1, flat slate.** A dark slate panel, monospace type (JetBrains Mono style) and a solid blue selection bar with square ends. Variants:
  - an `Apps :: Search...` prompt over a two-column list where descriptions are in italics, e.g. "Firefox *(Web Browser)*", with pill mode buttons along the bottom;
  - a single horizontal strip in the style of dmenu;
  - a tall narrow column;
  - a vertical mode rail (Apps / Run / Files / SSH / Windows) on the left, where the active tab joins a 2px accent frame around the list like a folder tab.
- **Type 2, icon grids.** An 8×3 grid of large icons under a full-width search header filled with the accent colour, a single row like a dock, and an "Applications" pill label in front of the prompt.
- **Type 3, glass grids.** Translucent panels over a blurred desktop, a fullscreen grid, and a "huge tile" mode with two 200px icons under a centred `Search...`.
- **Type 4, terminal frames.** A one-pixel accent border, a dotted rule under the input, and plain-word mode tabs (`drun run files windows`) where the active word gets a fill.
- **Type 5, novelty.** The standouts are:
  - **notebook paper**: blue ruled lines, a red margin rule, handwritten font, an "Applications" label in the margin and a `58/58` count at the right of the prompt;
  - a **pastel gradient** (pink → lilac → blue) behind white cards in a 3×3 grid, with coloured pill tabs (APPS / FILES / WINDOW);
  - a white card with gradient pill tabs and a selection filled with an orange gradient;
  - a **flower photo** background with a frosted white input and list.
- **Type 6, image split.** A 50/50 split. The left half is an illustration (neon alley, vaporwave portal, bird, astronaut), with the search field floating over its top and four mode pills (APPS RUN FILES WINDOW) over its bottom. The right half is the icon list, and the selected row is filled with an accent colour sampled from the art (magenta, coral, sage, teal).
- **Type 7, banner header.** The image becomes a banner about a third of the window high. The search field and round icon mode buttons sit on top of the banner, and the list sits below in one or two columns. One variant puts three huge app tiles under the banner.

### newmanls/rofi-themes-collection
[github.com/newmanls/rofi-themes-collection](https://github.com/newmanls/rofi-themes-collection), about 1k stars (lr-tech/rofi-themes-collection is the same set):
- **spotlight**: a rounded pill input with a light outline and a `drun` prefix, over a translucent grey sheet on a mountain photo. The selected row is a full-width pastel pill.
- **launchpad**: a fullscreen grid of macOS-style icons on the wallpaper, with a tiny centred search pill at the top.
- **rounded-nord-dark / squared**: compact cards. The squared variant has a row of coloured dots on top that switch modes.
- **windows11-grid / list**: a frosted Start-menu panel.
- **tokyonight-fullscreen-4k**: a 3-column grid of cream tiles on navy.

### catppuccin/rofi
[github.com/catppuccin/rofi](https://github.com/catppuccin/rofi), 452 stars. It supplies palettes only (Latte, Frappé, Macchiato, Mocha) on rofi's default layout. It matters as a source of colour, not of layout.

## 2. Competitions and dotfile showcases

### Hyprland ricing competitions
[hypr.land/hall_of_fame](https://hypr.land/hall_of_fame) lists five contests with published winners. The [5th competition rules](https://hypr.land/news/ricingComp5) judge theme adherence, creativity and effort, and ban AI-generated art. Winners with standout launcher or panel ideas:
- **SPACE**, Ilyamiro, 3rd in #5 Moon ([repo](https://github.com/ilyamiro/hypr-comp)). App icons with tiny mono labels are scattered across and around a **moon disc** over an Earth-from-orbit wallpaper. Small glass widgets (workspace keypad, tray, toggles) orbit the rim, and a single outlined capsule `Search applications...` sits at the bottom centre. The launcher is a world rather than a list.
- **Duskhide**, Flafy, 3rd in #4 Fantasy ([repo](https://github.com/flafydev/fantasy_rice)). Panels sit in **ornate gold frames with star-shaped corner pieces** over a dark forest painting. List rows are separated by thin violet-to-blue gradient rules with gold title text. Other details are a parchment-scroll notification and a curved dock of crystal icons.
- **Golden Era**, VDawg, 3rd in #3 Space ([repo](https://github.com/vdawg-git/space_dots)). An amber CRT-style panel with a big katakana logo and fetch text in glowing orange.
- **Globes**, Aylur, 2nd in #3 ([repo](https://github.com/Aylur/dotfiles/tree/ags-pre-ts)). A night-sky desktop. Its launcher is a dark list panel with rows of icon, title and small description.
- **Hybrid Summer**, end_4, 1st in #2 ([repo](https://github.com/end-4/dots-hyprland/tree/archive/hybrid-summer)). A dense terminal-and-widget rice built around a huge segmented clock.

### end-4/dots-hyprland ("illogical-impulse")
[github.com/end-4/dots-hyprland](https://github.com/end-4/dots-hyprland) is built on Quickshell with Material You colours taken from the wallpaper. Its **overview** shows workspaces with live window previews, and typing in it turns into search; an AI sidebar runs Gemini or Ollama. The README's screenshots are on signed URLs that expire and were not viewable.

### caelestia-dots/shell
[github.com/caelestia-dots/shell](https://github.com/caelestia-dots/shell), viewed in its demo video:
- A thin frame runs around the whole screen, and every panel grows out of that frame as a **drawer**.
- The launcher rises from the bottom edge, with the search field at the bottom and results stacked above it. Each row is an icon, a title and a muted one-line description.
- `>` lists actions (Scheme, Wallpaper, Variant, Light, Dark, Lock, Sleep). `>wallpaper` swaps the list for a **horizontal strip of wallpaper thumbnails** (the config shows an odd number, so one sits in the centre) above the input.
- The colour scheme changes live with the wallpaper.

### HyDE
[github.com/HyDE-Project/HyDE](https://github.com/HyDE-Project/HyDE) offers 12 rofi launcher styles, all recoloured by "wallbash" from the wallpaper:
- small translucent cards with soft radii;
- several with a **cropped slice of the wallpaper as an image pane** inside the card;
- a dock-style icon row;
- a minimal pill.

It also has:
- a **launcher-style picker**: wireframe thumbnails of each layout in a horizontal carousel, with the chosen one enlarged and highlighted;
- a **wallpaper picker**: tall portrait cards in a row;
- a **game launcher**: a grid of Steam box art, plus a variant with a list of cover thumbnails along the left edge.

### Ax-Shell
[github.com/Axenide/Ax-Shell](https://github.com/Axenide/Ax-Shell), now archived in favour of Ambxst. A black **notch** sits fused to the top bar, with concave corners where they meet, and it **expands downward** into each tool:
- a launcher (`cal` → Calculadora / Calendario rows with a pill-shaped selection);
- a wallpaper grid with a list of Material scheme variants beside it;
- a row of power icons;
- a colour-picker toast.

### Others named
- **JaKooLit** has an overview styled as a phone control centre ([itsfoss roundup](https://itsfoss.com/best-hyprland-dotfiles/)).
- **ML4W** and **DankMaterialShell** ([repo](https://github.com/AvengeMedia/DankMaterialShell)) offer Spotlight-style search over apps, files, emoji, windows, calc and commands, with matugen colours. No viewable launcher screenshot was found for either.
- No curated awesome-ricing list was found ([fdw/awesome-ricing](https://github.com/fdw/awesome-ricing) returns 404).

## 3. Other Linux launchers
- **Sherlock** ([repo](https://github.com/Skxxtz/sherlock), GTK4/Rust):
  - a dark wine radial gradient with a giant embossed wordmark behind a bordered search card;
  - results grouped under an `All` category label;
  - **widget results**, such as a full-width weather tile in lavender glass ("Bremen ↗ 10 km/h", 13 °C) and a now-playing row with album art;
  - `⌘1…⌘4` keycaps on the right;
  - lower rows fade into the background.
- **Walker** ([repo](https://github.com/abenz1267/walker)). A navy panel with a hairline border and rows of icon, title and grey subtitle with an F-key hint at the right. Its footer is a row of **keycap chips with captions** (`open+next / shift return`, `pin / ctrl p`).
- **anyrun** ([repo](https://github.com/anyrun-org/anyrun)). A plugin-driven panel with a cyan border over the wallpaper. Plugin result groups are stacked with no headers (open windows, apps, Unicode symbols, file paths, a dictionary definition), each in its own row shape.
- **hyprlauncher** ([wiki](https://wiki.hypr.land/)). **Oversized type**: about 32px result names and a large input on a dark maroon panel, with no icons.
- **Vicinae** ([repo](https://github.com/vicinaehq/vicinae)), a Raycast clone for Linux. A dark glass panel shows `Favorites` / `Suggestions` sections. Each row has a coloured square icon, title, muted subtitle, alias chip and a right-aligned type label ("Command"). The footer bar holds a clock on the left and `Open command ↵ | Actions Ctrl B` on the right.
- **Ulauncher** ([themes docs](https://docs.ulauncher.io/en/stable/themes/themes.html)). White cards with a large input, a cog at the right, and two-line rows with 32px icons. **Matched letters are tinted in the accent colour**, and `Alt+1…` hints sit on the right.
- **Kando** ([kando.menu](https://kando.menu/), [themes](https://github.com/kando-menu/menu-themes)) is a pie menu that opens at the cursor, with nested submenus picked by gesture. Themes:
  - *Adwaita Circles*: white icon discs in a ring, with a label pill on hover;
  - *Nether Labels*: black label pills radiating from a central badge;
  - *Neo Ring*: glowing neon rings with a "beam" to the hovered item;
  - *Hexperiment*: honeycomb hexagons;
  - *Navigation*: a segmented ring with an accent wedge.
- **fuzzel / wofi / albert**: plain GTK/Qt panels, styled only through CSS or theme files. Their value is minimalism, not distinct layouts.

## 4. Non-Linux standouts
These were not viewed this session; the descriptions come from documentation and product knowledge.
- **Raycast** ([theme manual](https://manual.raycast.com/themes)):
  - a fixed 750px window with a large borderless input on top and a hairline divider;
  - sectioned lists (Favorites / Suggestions / Commands) with a right-aligned type label per row;
  - a footer action bar (primary action ↵, `Actions ⌘K` opening a secondary menu);
  - Theme Studio recolours the background, text and accent.
- **Alfred** ([appearance help](https://www.alfredapp.com/help/appearance/)). Its theme editor works on any element by direct manipulation: fonts, sizes, opacity, window blur, ⌘-number hints, and the hat and cog icons. The window defaults to centre-top.
- **macOS Tahoe Spotlight** ([MacStories](https://www.macstories.net/news/macos-tahoe-the-macstories-overview/), [TechCrunch](https://techcrunch.com/2025/06/09/apple-updates-spotlight-to-take-actions-on-your-mac/)):
  - a Liquid Glass capsule;
  - four browse buttons beside the field (Applications, Files, Actions, Clipboard, ⌘1–⌘4) that filter results;
  - **quick keys** (`sm` → send message).
- **Arc command bar**: a centred floating card over a dimmed window that mixes "Switch to Tab", history and commands, tinted with the current Space's colour. **Dia** carries this over with AI chat.
- **Linear**: a ⌘K modal that starts with a **context chip** (the selected issue), then the input, then grouped commands with keycap shortcuts on the right.
- **Superhuman**: ⌘K shows each command's shortcut beside it, so it teaches the shortcuts as you use it.
- **Warp and Zed**: palettes in a minimal list with keybinding chips. Warp adds category prefixes.
- **Obsidian Omnisearch** ([repo](https://github.com/scambier/obsidian-omnisearch)). Results carry a title, a path and a **content excerpt with highlighted terms**. It switches between vault and in-file search, filters with `.md` / `.jpg`, and can insert a `[[link]]` from a result.

## 5. Reusable patterns

1. **Image side-panel.** Half the window is artwork and the list is the other half, with the selection colour sampled from the art. *adi1090x type 6, HyDE.* The image gives a utilitarian list mood and a sense of place. For notes, it could show the selected note's cover or an image from a block.
2. **Banner header with the input embedded.** *adi1090x type 7.* It is quicker to read than a side panel and keeps the list wide.
3. **Split list + live preview.** *Omnisearch-style excerpts, HyDE thumbnails, the vertical cover list in HyDE's game launcher.* A note launcher needs this most: a block or note preview on the right.
4. **Mode pills / tab row.** Pill tabs under or inside the input, coloured per mode. *adi1090x types 5–7, Spotlight's four buttons, the squared theme's coloured dots.* It makes scope (Notes / Blocks / Tabs / Chat) visible and clickable, with ⌘1–⌘n.
5. **Vertical mode rail joined to a framed list.** *adi1090x type 1.* The active tab merges into the list border like a folder tab, which reads as clear hierarchy.
6. **Inline widget results.** A rich tile (weather, now playing, calculator, AI answer) is ranked inside the list. *Sherlock, anyrun.* This suits an "Ask AI" tile, a math result, or a card for an open tab with its favicon and screenshot.
7. **Sectioned list + type labels + action footer.** *Raycast, Vicinae, Walker, Linear.* It scales to many sources while staying calm, and the footer shows what ↵ and ⌘K will do.
8. **Keycap chips everywhere.** Number hints, shortcut caps, and footer chips with captions. *Walker, Sherlock, Ulauncher, Superhuman.* They teach the keyboard and add fine detail.
9. **Fullscreen or large-tile grid.** *newmanls launchpad, tokyonight-fullscreen, adi1090x type 3, HyDE's box-art grid.* It suits applets and image-heavy results (the Library or Artboard applets).
10. **Drawer from the screen edge or a notch.** The launcher grows out of the window frame or a top notch with concave corners. *Caelestia, Ax-Shell.* It feels native to the app and lends itself to motion.
11. **Bottom input, results above.** *Caelestia, Ilyamiro's SPACE capsule.* The prompt sits like a chat composer, which suits AI chat continuing from search.
12. **Pie or radial and spatial layouts.** *Kando themes; Ilyamiro's icons around the moon.* Good for a small set of favourite applets or quick actions at the cursor, not for search.
13. **Oversized typography.** Huge result text, a giant wordmark or a large prompt glyph. *hyprlauncher, Sherlock, the big centred `Search...` in adi1090x type 3.* Confident, with editorial contrast.
14. **Material or texture skins.** Notebook paper, gold filigree frames, an amber CRT. *adi1090x type 5, Duskhide, Golden Era.* A distinctive skin for a notes product (ruled paper fits literally).
15. **Wallpaper-derived colour and glass.** Translucent blur over the desktop, with the accent pulled from the image. *HyDE wallbash, caelestia/end-4 Material You, Tahoe Liquid Glass, newmanls spotlight.* The launcher looks like part of the environment.
16. **Match highlighting and excerpts.** Accent-tinted matched characters and term-highlighted snippets. *Ulauncher, Omnisearch.* Essential when searching block content rather than titles.
17. **Horizontal carousel picker.** The centre item is enlarged among odd-numbered thumbnails. *Caelestia's wallpaper strip, HyDE's style and wallpaper pickers.* It suits themes, recent canvases or tab thumbnails.
