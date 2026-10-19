# Note creation · 0.2.73

## Workflows

- **Cmd/Ctrl+N / New note:** immediately create a unique timestamp note (default `YYYYMMDDHHmm`) using the unique folder/template. Empty unique folder falls back to the named-note inbox. Collisions append `-2`, `-3`, etc. rather than inventing a future creation time. An optional suffix is available in the chooser. New notes open in Write with the first template cursor, or at the end.
- **New note options / Cmd/Ctrl+Shift+N:** unique, named, daily or enabled review periods; template selection, prompt fields, destination, preview, cancel and create/open. Template errors prevent creation.
- **Cmd/Ctrl+Shift+D:** open or create today’s daily note. Calendar dates and review buttons share the same host implementation.
- **Insert template / Cmd/Ctrl+Shift+T:** insert into the active Write note at the saved editor selection. Merge missing YAML properties and list values, retaining existing scalar values. Template move/rename directives do not move the existing note. Full-document source mode keeps insertion/property merge in a single editor transaction; live preview inserts the body through the editor and merges properties through the ordinary property/draft path.
- Settings → **Notes & templates:** unique/named defaults; templates folder and formats; periodic enablement, folder, format, template. Explicit Save note settings commits the section. Folder and template inputs are editable comboboxes with matches from indexed vault paths; arrows/Enter choose, Escape dismisses. A new folder can be typed and is created only with a note.

As of 0.2.144, opening or reopening a vault restores its workspace without opening or creating today’s note. Legacy `dailyStartup` and Obsidian `autorun` values are ignored. The ribbon, keyboard shortcut, and calendar still open daily notes explicitly.

## New-note properties (0.2.205)

Macklin asked that every new note start with the frontmatter his Unique Note template gives a Zettel, linked to the current daily note:

```yaml
---
date: "2026-09-26"
tags:
  - unique-note
aliases: []
related:
  - "[[2026-09-26]]"
---
```

- `date` is the creation date. `related` links to that day's daily note, named with the configured daily format (its last path segment). The daily note is linked, not created.
- Only unique notes (Zettels: ⌘N, the ribbon and launcher, and PDF captures) are tagged `unique-note`, as shown above. Macklin asked that the tag not go on everything, so other notes start with `tags: []`.
- `src/creation/note-properties.ts` adds these to the note's initial content at creation. Properties already present are kept: a template's `date` wins, a unique note's `tags` list gains `unique-note`, and `related` gains the daily link.
- They lead a header that has none of them, such as a drawing's `drawing: v1` or a book note's `book:`. A template that set some of them gets the rest after its own. Unreadable YAML is left untouched. A template cursor stays on the same text.
- The `second-brain` tag in Macklin's reference note is a topic tag he added to that note. It isn't part of the defaults.

**Where it applies:** every note the app creates:
- unique notes (⌘N, ribbon, launcher) and PDF "Annotate in note" captures;
- named notes (the creation dialog, Search's Create page, "Save edits as a new note");
- pages opened from an unresolved link or tag;
- drawings (New tab → Drawing, `/drawing`);
- Ebook highlights and bookmarks notes;
- chat conversation notes (their first write, or rewrite after deletion), dated by the day the chat began;
- File explorer New note, which previously created an empty file.

The creation dialog's template preview shows the properties the note will start with.

**Not applied:**
- Daily and other periodic notes keep their own templates. They are what `related` links to.
- Duplicates and copies keep their source content.
- Insert template adds only the template.

## Existing Obsidian configuration

Read-only inspection of `.obsidian/app.json`, `zk-prefixer.json`, `daily-notes.json`, `templates.json`, `plugins/templater-obsidian/data.json`, and `plugins/periodic-notes/data.json`. No plugin code is loaded. Symlinked settings are ignored. Explicit `.second-brain/settings.md` values take precedence. Load Obsidian settings fills a draft for review and Save; it never changes Obsidian files. The actual configured unique and daily templates were inspected; configured Templater folder assignments were empty.

New daily/periodic notes use an exact configured path, with Moment format subdirectories supported. Weekly/quarterly/etc. template dates use the start of the requested period. Existing files are returned untouched, even if the configured template has since changed or disappeared. Ordinary unique captures retain their creation time; selected historical daily notes use their requested date. A template referencing `tp.file.title` as a date uses the explicit creation context, avoiding the invalid-date behavior of parsing a compact Zettel filename as `YYYY-MM-DD`.

## Replaceable Templater compatibility adapter

`src/creation/templater-compatibility.ts` is an intentionally bounded adapter, separate from creation, settings, persistence, and date/path planning. It does **not** embed or evaluate Templater JavaScript.

Supported: core `{{title}}`, `{{date[:format]}}`, `{{time[:format]}}`; `tp.file.title`; quoted-format `tp.file.creation_date`; `tp.date.now` with numeric day offset and optional file-title date arguments; numbered `tp.file.cursor` (first marker receives focus); the common Untitled title-prompt/rename idiom; simple `let variable = await tp.system.prompt(...) ?? "default"`; static JSON-array suggesters; `tR += variable`; template-literal variables and static `tp.file.move` destinations for named creation.

Unsupported programs fail clearly before any note file is written. This includes dynamic vault enumeration and folder chooser code in the inspected Person template, arbitrary control flow, user scripts, system commands, and full Templater execution. Folder/file template rules, multiple-cursor tab traversal, and editable custom scripting are not implemented. Unique and periodic filenames/destinations remain controlled by their configured creation rule, even if a template contains a move. These limits are surfaced in Settings and template preview.

## Boundaries and performance

Vault-root checks at IPC/service boundaries; schema-decoded requests; visible relative paths only; no symlink traversal; exclusive file creation; 5 MB limit. Host mutations are serialized. Creation updates only the new document, parent folders, page resolver, and search index; no whole-vault rescan/read is required. Template preview reads only its selected file and settings, and is debounced/cancelled when inputs change. Calendar uses indexed metadata and configured format parsing.

## Validation

Checkbox alignment correction (0.2.74): startup and periodic enablement checkboxes keep a fixed 16 px footprint beside their labels. Full-width dialog text-input rules exclude checkboxes and radios. `npm run test:creation-checkbox-layout` checks actual checkbox/text bounds and label toggling at wide and narrow window sizes.

`npm test`: date/template expansion, inspected Unique Note idiom, prompted fields, unsupported scripts, settings inheritance/override, collisions, all periodic types, nested date folders, unchanged existing entries, unsafe paths, symlinks, merged template properties and serialized host daily opens.

`npm run test:note-creation`: isolated Electron vault; default one-action Zettel creation, cursor/typing/autosave, repeated capture, named/template creation, folder/file autocomplete, saved destinations, historical daily rendering, preserved existing entry, template insertion.

`npm run test:calendar`: configured existing/created paths, keyboard/month navigation, settings, narrow pane and layout persistence.

Behavior references, consulted September 23, 2026: [Unique Note Creator](https://obsidian.md/help/plugins/unique-note), [Templates](https://obsidian.md/help/plugins/templates), [Daily Notes](https://obsidian.md/help/plugins/daily-notes), [Periodic Notes](https://github.com/liamcain/obsidian-periodic-notes). No plugin implementation copied. Moment 2.30.1 supplies compatible formats and is MIT licensed; notice included in the packaged app.

Creation responsiveness (0.2.80): matching watcher revisions suppress redundant file-add notifications; newly created parent directories are checked against the updated catalog before notifying. Previously these events triggered a full vault scan that held up subsequent creates and autosaves. `npm run test:note-create-speed` measures three rapid captures in a 6,000-note vault, verifies template cursor focus and immediate typing persistence, and requires each editable note within 300 ms. Measured before: 134 / 895 / 754 ms; after: 143 / 121 / 118 ms. These are local fixture measurements, not a zero-latency guarantee. Host watcher tests cover genuine external edits, new files/folders, and deletions.
