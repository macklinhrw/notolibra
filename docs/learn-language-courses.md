# Learn: language courses and memory at scale

Status: designed November 4, 2026; phase 1 built the same day, phase 2 (its model, tools and screens), 3 (lists) and 4 (the Japanese pack: its data, reviews, renderers, guide and `lookup_word`) and 5 (Macklin's TOBIRA course, made through the tutor's tools) November 5 ([Built](#built)). Macklin asked how a Japanese course would fit Learn, given what remlang (`~/Programming/remlang`, his Expo study app) already does: "it supports things like stroke order, intonation review; we would need to support those types - and also, its different from other courses because there is a large difference in the number of memory/flashcards, and we need to make sure our UI handles this gracefully without overloading lists". This note is the design that came out of that conversation. Decisions in Macklin's words are quoted; everything else is a default open for his review ([Open questions](#open-questions)).

## What stays and what changes

Learn's teaching model already fits a language: grammar and usage are skill atoms (study, practices, checks, assignments, placement), and words and kanji are memories reviewed with FSRS-7 under the existing daily limits, not interleaved ([course design](learn-course-design.md#question-types-follow)).

What doesn't fit is the memory layer, built for a few dozen hand-written cards per lesson ([Learn](learn.md#storage)):

| Today | A Japanese course needs |
|---|---|
| A memory atom is one question and one answer, one schedule | One item (a word, a kanji) with several reviews, each with its own schedule |
| One way to review: show the answer, rate it | Review kinds: stroke order, pitch accent, listening, typed reading |
| One Markdown note per memory, FSRS fields in its frontmatter, found by walking folders | 2,136 jōyō kanji and 6–10k words, 2–4 reviews each: 20–40k reviews |
| A memory is queued once its skill is begun, all of a skill's memories at once | Cards appear as each word is taught, a few at a time |
| Every memory drawn on the map as a moon of its skill | Hundreds of cards per skill or unit |
| Atoms belong to one lesson (`same_as:` parsed, not shared) | One word shared by every course that teaches it ("the remlang problem", [Learn](learn.md#engineering-defaults-the-notes-open-questions)) |

The rest of this note covers each change. The teaching model, FSRS, the queue's order and the limits are unchanged.

## 1. Decks: many cards in one note

Macklin: cards "ideally … stay in the vault as notes, but maybe not one note per card as before; the idea is that the state is markdown and you dont need to export any database info if you want to move to a different computer or back things up". And: "cards should be flexible and could be quite long, and carry extra metadata".

**A deck note** (`type: memory-deck`) holds one unit's cards, in the lesson's `Atoms/Decks` folder. A Japanese course is a couple of hundred deck notes, not tens of thousands of files.

```markdown
---
type: memory-deck
lesson: "[[Tobira]]"
pack: japanese
taught_in: "[[Tobira 1.pdf#page=74]]"
fields: [word, reading, meaning, pitch, examples, mnemonic]
reviews:
  - name: recognition
    front: [word]
    back: [reading, meaning, examples, audio]
  - name: production
    front: [meaning]
    back: [word, reading]
  - name: pitch
    kind: pitch
    front: [word]
    back: [pitch]
  - name: stroke
    kind: stroke
    front: [meaning]
    back: [word]
---

## 食べる
id: jmdict-1358280
reading: たべる
pitch: 2
audio: "[[Audio/Lesson 3 vocabulary/食べる.mp3]]"
taught_in: "[[Tobira 1.pdf#page=74]]"
tags: [verb, ichidan]

### Meaning
to eat; (figuratively) to live on, make a living

### Examples
- 朝ご飯を**食べ**ましたか。 Did you eat breakfast?

![[taberu.mp3]]

### Mnemonic
…
```

- **A card** is a `##` section. Its first lines, up to the first blank line, are its properties (any keys, YAML values). The rest is Markdown of any length: lists, images, audio, math, links.
- **Fields** are the deck's named properties and `###` subsections, continuing memory atoms' `## Question` and `## Answer`. A card may leave fields out or add subsections the deck doesn't list.
- **Reviews** are declared once per deck, as fronts and backs drawn from fields, after Anki's note types (fields plus card templates): a list, each with its `name`, `kind`, `front` and `back`. A review without `kind` is a flip card. A deck with no `reviews` has one, `recall`: the `question` field (else the heading) on the front, `answer` (else the card's text) on the back.
- **`audio`** is the card's clip ([Card audio](#card-audio)): played on its first look and on any review that lists `audio` on a side. Audio embedded in a field (`![[taberu.mp3]]` above) plays too.
- **`id`** names the card: a pack's dictionary entry (`jmdict-1358280`) or a slug. Schedules and the log key on it, so renaming the heading or fixing a field keeps the history. Learn writes one when a card has none.
- **A card can move to its own note:** the deck keeps `## [[食べる]]` in its place, and Learn reads both the same way.
- **Today's memory atoms are migrated** (Macklin: "you could migrate these"), so decks are the one format for cards. Once, per lesson, each unit's memories become a deck (`Atoms/Decks/Unit <n> memories.md`; `Memories` for a lesson of one unit), one `recall` card each, with `id` from the note's title, its own `requires`, its question and answer as fields, and its FSRS memory and last result written to the schedule note unchanged. A card's review is named by the card's heading, the memory's title, so `sequence`, `requires` and the log still find it by name and nothing is rewritten. The old notes are moved to `Archive/Memory` in the lesson's folder (which the scan skips), not deleted. `write_atoms` stops making memories; `write_deck` does.

Property lines under a heading are a new convention in this vault. The note editor shows them as plain text until it learns to show them as a property block.

### Card audio

A card's sound is first-class: a field, played where the field is shown, with its own key and an autoplay setting (built November 5, 2026; `learn::audio`, `applets/chat/src/learn/card_audio.rs`).

- **The field:** `audio: "[[Audio/Beginning 1 vocabulary/私.mp3]]"`, one line under the heading. Its value is a vault path or a link: a wiki link (with `!` or not), Anki's `[sound:私.mp3]`, a Markdown link `![](Audio/私.mp3)` or a bare path. The file is mp3, m4a, aac, wav, aiff or flac (what the platform's player decodes; not Ogg).
- **Found** as Obsidian finds a link from the deck note: the path from the deck's folder or any folder above it (so a lesson-relative `Audio/…` works), from the vault's root, then the one file in the vault with that name.
- **Where it plays:** a play button, named by the clip's file, after the text of:
  - the first look and the Cards tab's card, for the `audio` field and each clip embedded in the card's text and fields;
  - a review's front or back whose fields include `audio`, and for clips embedded in the fields it shows.

  A pack's kind that draws its own front (`pitch-listen`, `pitch`, `reading`, `stroke`) has its front's clips neither drawn nor played; its back's are.
- **Autoplay** (`autoplay_audio` in `Learning/Settings.md`, on by default, a switch in the course page's Settings tab under All lessons, or `set_limits` with `scope: all lessons`): the first look plays its clip when it shows; a front with a clip plays it (a listening review); when the answer shows, the back's clip plays, unless the front just played the same one.
- **R** plays the clip again, as Anki's replay key: the back's once the answer shows, else the front's or the first look's. The review screen's other keys are Space, Return, 1–4 and a kind's digits; an answer box keeps its own keys.
- **Playback:** the platform's player (AVFoundation on macOS, as notes' audio embeds), which decodes off the UI thread. The clip is found and its length read on the background executor. One clip plays at a time; the next card, or leaving the review, stops it. The clip is a source in the app's Audio panel, at the master's and the pane's volume.
- **A review with `audio` on a side is made only for cards that have a clip**, as any later review with an empty side isn't made: a deck can add `{ name: listening, front: [audio], back: [word, reading, meaning] }`, and only cards with a clip get it. The joined text of a side (the tutor's view of a card, a `type` review's answer) leaves the link out.
- **Checked:** `write_deck` refuses an `audio` value that isn't a clip, names the formats, and writes a clip it can't find but reports it ("…isn't in the vault"); `lesson_tool check` lists every card's missing clip; `import_deck` maps a column of clips to `audio`.
- **Not yet:** a player inline where an embed sits in the text (it is drawn after the field's text), a clip's length or progress on its button, and playback on Windows and Linux (the button shows; nothing plays).

### Schedules

Each deck has a schedule note beside it, `Tobira L3 vocabulary.schedule.md`, written only by the app, one line per review:

```markdown
- jmdict-1358280 · recognition · s=12.4 d=4.1 sf=10.2 last=2026-11-04T09:00:00Z due=2026-11-20T09:00:00Z reps=5 lapses=0 score=1
- jmdict-1358280 · pitch · s=2.1 d=5.6 sf=1.8 last=2026-11-04T09:02:00Z due=2026-11-06T18:30:00Z reps=2 lapses=1 score=0
```

Each line is a list item, so the note reads as a list in any Markdown view. `score` is the last result (0 to 1), as `last_score` was.

Kept apart from the deck so the learner and the tutor edit cards without the app rewriting them on every review, and a sync conflict lands on a schedule line, never on content. A review rewrites one small file. A review not yet started has no line.

### The review log

Reviews are appended to Markdown logs, split by month (`Review log 2026-11.md`), since 300 reviews a day is ~100k lines a year. FSRS can replay a log, so a damaged or missing schedule note can be rebuilt from it.

### The cache

On start, Learn reads deck and schedule notes into an index (cards by id, reviews by due time, counts by unit, review kind and state), updated as notes change. The queue, the review screen, the Cards tab and the tutor's tools read it. It is a cache in the app's support folder, rebuilt from the vault whenever it's missing or stale, like `vault_index`: the vault alone is the backup.

## 2. When cards first appear

Macklin: "when do the flash cards first appear? ideally after they are first taught, and not all at once".

- **Gated on where the card is taught.** A card's `taught_in` (or its deck's) names the place it is introduced: an explainer section, a page range of a PDF or book, a passage, a video's time. It is the same idea as a practice's `after:` ([practice inside study](learn-course-design.md#practice-inside-study)), pointing at a place inside a content item. A card is *taught* once the learner is past that place: from explainers' reading records today, and from PDF, book and video positions once those are tracked (open in the [course design](learn-course-design.md#12-engineering-defaults-open-for-review)); until then, Mark done on the content item, or its skill set aside as known ("I already know this", or the tutor's `retire_atom` as known: [taught when set aside](#taught-when-set-aside)). This replaces "every memory has a skill" for deck cards.
- **Paced by the existing limits.** Taught cards start in the order they were taught, within `new_per_day`. The rest wait as *taught, not started*: a count on the dashboard and a filter in the Cards tab.
- **A first look, then the first review.** A card's first appearance teaches: every field (for a word: reading, pitch, stroke animation, an example, its audio), then Continue. It isn't an FSRS review. The first review comes at the end of the session or the next day.
- **Reviews arrive in steps.** A card's reviews start one stage at a time:
  - recognition first;
  - production and pitch once recognition has a stability of 3 days or more;
  - stroke for kanji once production has, or when a deck says writing is taught (`stroke: { …, after: "[[Tobira 1.pdf#page=80]]" }`).

  A deck can change the stages (`stages:` in its frontmatter). Reviews of one card are never shown the same day as each other, except a miss coming back.

### Limits are settings, the defaults a guide

Macklin: limits "should be able to be manually set by the user or set for them by the tutor on request; the defaults are just a guide".

Today a lesson's `new_per_day` and `reviews_per_day` are in its note, editable only by hand, and the limits across lessons are constants (`learn::library::DAILY_NEW`, 30; `DAILY_REVIEWS`, 300). Instead, every limit and threshold is a setting with a default:

| Setting | Where it's kept | Default |
|---|---|---|
| New cards and reviews a day, across lessons | `Learning/Settings.md` (frontmatter), so it moves with the vault | 30 and 300 |
| New cards and reviews a day, per lesson | the lesson note, as now | from its minutes a day (one new per three minutes, ten reviews per new), else 10 and 100 |
| Per review kind, optional (`new_per_day: { stroke: 5 }`) | the lesson note or a deck | none |
| The stages (when production, pitch, stroke and new senses start) | a deck's `stages:`, or the lesson's | recognition at 3 days' stability |
| Card audio plays by itself (`autoplay_audio`, [Card audio](#card-audio)) | `Learning/Settings.md` | on |

- **The learner sets them** in Learn: the course page's settings (the lesson's limits, its stages) and Learn's settings (the limits across lessons). Each shows its value and where it came from: *default*, *set by you*, *set by the tutor*.
- **The tutor sets them when asked**, with `set_limits` (any of the settings above, with a one-line reason in the lesson's log). It never changes them on its own. When the queue shows a strain, such as taught cards piling up unstarted or reviews past the limit for days, the tutor says so and proposes a change, which the learner accepts or not.
- **A value set by the learner or the tutor stays** until changed. The lesson's limits are worked out again from its minutes a day only while they are still the default.

### Senses: a word grows as it is taught

Macklin: "the important information here is what entries/senses of the words definitions to cover and when … only use those defs as they appear and gradually grow knowledge of a singular word in a guided way helpful to the learner (rather than assualting them with the full dictioanry defintion at the beginning)".

- **A card teaches senses, not an entry.** A dictionary card lists the senses taught so far, each with where it was taught:

  ```markdown
  ## する
  id: jmdict-1157170
  senses:
    - { sense: 0, taught_in: "[[Tobira 1.pdf#page=40]]" }   # to do
    - { sense: 3, taught_in: "[[Tobira 1.pdf#page=118]]" }  # to put on (a tie)
  ```

  The card shows only those senses, in the dictionary's own wording, in the order they were taught. The rest of the entry stays folded on the card's page and is never on a review.
- **A later lesson adds a sense, not a card.** A deck that teaches a known word in a new sense references the card (`## [[jmdict-1157170]]`) and adds `{ sense: N, taught_in: … }`. When that place is reached, the new sense gets a first look of its own, shown beside the senses already known, since the contrast is what's being taught.
- **A new sense has its own review until it holds.** Its front is an example sentence for that sense (JMdict's sense-linked examples, else Tatoeba), with the word marked; the answer is that sense. Once its stability reaches the recognition stage's (3 days), it joins the word's recognition review, whose back then lists every taught sense, newest marked. Production is per sense from the start: "to put on (a tie)" asks for する just as "to do" does. The word's existing schedules are untouched; nothing resets.
- **Any course or the tutor grows a word the same way.** `lookup_word` returns an entry's senses with ids; `write_deck` adds the sense a reading or explainer actually uses. A word met in a novel adds that sense to the card from TOBIRA.
- **Matches to check, never the whole entry.** remlang's TOBIRA import (1,527 rows) linked 1,094 rows to exact senses (976 to one sense), fell back to "all senses" for 121, and matched nothing for 312 (counting words, expressions, conjugation drills among them). Some exact links look wrong: L11's "to run a shop" is linked to する's sense 0, "to do". So an import never falls back to every sense: an unmatched or all-senses row becomes a card marked *Needs a sense*, a filter in the Cards tab, which the tutor proposes a sense for and the learner confirms. Until then the card shows the learner's own gloss from the list.
- **The list's own gloss is kept, not shown.** An imported row keeps its source gloss as `list_gloss`, used to check and redo the match. It stays in the learner's vault, like the list.

### Macklin's TOBIRA lists

The source for his TOBIRA decks is his vault, `books/Textbooks/Japanese/Tobira Study Lists` (made October 26, 2026; Macklin: "updated and more accurate"), not remlang's decklists. Each list is a note and a CSV beside it:

| List | Rows | Where each is taught |
|---|---|---|
| `Tobira Vocabulary` (Beginning I & II) | 1,481 | lessons (`lessons`, `first_lesson`); the index's page, not the lesson's |
| `Tobira Intermediate Vocabulary` | 741 | lesson, section and `pdf_page` |
| `Tobira Kanji`, `Tobira Kanji Words` | 329 kanji, 2,105 words | lesson, `pdf_page` |
| `Tobira Intermediate Kanji`, `… Kanji Words` | 283, 442 | lesson, `pdf_page` |
| `Tobira Grammar`, `Tobira Intermediate Grammar` | 232, 124 | lessons, `pdf_pages` (229 of 232; all of Intermediate's) |

The vocabulary was taken exactly from the publisher's index PDFs, not by OCR, and checked against them. remlang's lists (1,527 rows, transcribed by lesson in `~/Programming/anki-japanese-deck`) cover Beginning vocabulary only, with counting words.

**Which senses each lesson teaches.** The Beginning index gives one entry per word with every lesson it appears in, its glosses merged. The vault note says the index "does not say which sense belongs to which lesson". Two sources narrow it:
- **The index's ＊.** The note keeps it as unexplained. All 9 marks are on words taught in two lessons, and each marks a gloss of the later lesson: 出す's "to serve; to pay; to emit" (L16), 前's "before" (L16), どちら's "where; which way" (L19), かける's "to sit down" (L19), 受ける's "to undergo (a medical procedure)" (L19). So an unmarked gloss belongs to the first lesson and a marked one to the later.
- **remlang's per-lesson lists** split the 13 two-lesson words the marks don't cover: する L2 "to do", L6 "to put on (a tie)"; よく L2 "often", L10 "well"; 一番 L1 "number one", L10 "the first; the best; the most".

Where the index prints a word twice (出す, 受ける, どちら, 取る), the second entry repeats the first with the later lesson's glosses added, so the two entries are one card. そば, つける, 〜度 and はく are printed twice because they are different words, so they are separate cards.

**Matching.** The vault lists aren't linked to JMdict. The import matches them again, carrying over a remlang link when its reading, kanji and gloss agree. Grammar items become skill atoms, not cards. The kanji lists give `stroke` reviews their kanji and lessons.

**When each is taught.** Intermediate rows and kanji have their page, so each card's `taught_in` is that page of the textbook PDF in the vault. A Beginning word has only its lesson, so its `taught_in` is the start of that lesson's vocabulary in `Tobira I and II - Beginning Japanese.pdf`, a page found once per lesson.

## 3. Review kinds and packs

Macklin: the Japanese data comes over "as a sort of japanese language datapack, including stroke order + pitch recall, etc review types that are extensions to the flashcard learn applet system".

### Review kinds (Learn core)

A review kind is defined as question types are (`learn::question::Kind`): its fields, how it shows the front, what it takes as an answer, who grades it, and how a result becomes Again, Hard, Good or Easy. Learn's core ships:

- `flip`: show the back, rate it (today's review);
- `type`: type the answer, compared with the field and then rated by the learner, a near miss shown;
- `cloze`: a field with `{{c1::…}}` gaps, as Anki writes them.

A deck naming a kind the app doesn't have shows that review as `flip` with every field, and says which pack it needs. A kind a pack adds is unavailable, never an error.

<a id="the-registry"></a>**How a pack adds them** (built November 5, 2026: `applets/chat/src/learn/kinds.rs`). Learn's review screen, first look and Cards tab ask one registry, which knows no subject; a pack's module (`learn/packs/<pack>/`) fills it at startup (`packs::install`):

- **A review kind** is `kinds::ReviewKind`: its `id` (the deck's `kind:`), its `pack`, `unavailable(&KindInput) -> Option<String>` (why it can't run for this card: the pack's data missing, a field it needs absent; the review then shows as a flip card with that note), and `start(KindInput, Answered, window, cx) -> KindView`. `KindInput` is the card, the review, its front and back as fields (`learn::deck::Sides`), the deck's pack and when the card was shown. `KindView` is the view (any gpui view: it draws the front and takes the answer), the focus handle it wants when it shows, the keys it takes before the answer (`key`), and a probe for the hidden check. When the learner has answered, the view calls `Answered` once with an `Outcome`: the rating the app suggests (Again, Hard, Good or Easy), how it compares (`learn::typed::Verdict`) and a line saying why. The review screen then keeps the view (it shows the answer its own way), draws the back and the four ratings with the suggestion first; Return takes it, 1–4 or a click choose another (the learner's override), and only the chosen rating is written.
- **A field renderer** is `kinds::FieldRenderer`: its `pack`, the `fields` it draws (lowercase; `word` is the card's heading), `computed` fields it draws from the pack's data when a card doesn't have them, and `render(&FieldInput, colours, cx) -> Option<AnyElement>`, told the side (`Front`, `Back`, or `Look` for the first look and the Cards tab), so nothing of the answer shows on a front. A review's sides are drawn field by field (`kinds::side`): a field a renderer draws is its element, the rest Markdown as before; the first look and the Cards tab draw the heading and the renderers' fields first, then the rest (`kinds::look`, `Deck::first_look_without`).
- Registered with `kinds::register_kind(Arc<dyn ReviewKind>)` and `kinds::register_renderer(Arc<dyn FieldRenderer>)`; the first renderer to draw a field wins.

### Packs

A pack is a crate (`native/crates/packs/japanese`) that registers, for decks with `pack: japanese`:

- **review kinds:**
  - `stroke`: draw the character on a canvas, each stroke checked against its path as remlang's `stroke-canvas` does (direction, order, shape), with a hint after a wrong stroke; the app grades it (no mistakes Good, quick and clean Easy, hints Hard, given up Again), the learner can override; built on the `drawing` crate;
  - `pitch`: see the word and its reading, mark the accent (the mora where pitch drops, or heiban), shown against the right pattern after;
  - `pitch-listen`: hear two or more readings, choose the right accent; audio from the pack, else the `tts` crate;
  - `reading`: type the kana (romaji converted as typed), graded by the app;
- **field renderers:** furigana, the pitch-accent graph, stroke-order animation and stroke count, so cards look right in the review, the Cards tab, and when the deck note is read;
- **lookup:** given a word or a kanji, its entries (readings, meanings, part of speech, pitch accents, kanji, examples), to fill a card's fields;
- **a tutor tool**, `lookup_word`, so the cards the tutor writes come from the dictionary, not its memory. It takes a word and returns entries shaped as JMdict's (`kanji`, `kana`, `sense`), the format agents know from jmdict-simplified, with pitch and frequency added.

### The pack's data

Reference data isn't the learner's, so it lives in the app's support folder, not the vault: built once from pinned upstream sources into one compact file, reinstalled on a new computer. Cards point into it by `id`; a card keeps the fields it shows, so a deck reads without the pack.

A Rust pack builder in this repo makes it, porting remlang's Japanese seed logic (`scripts/seed/languages/ja/`: the UniDic and Kanjium pitch merge, its hardening and the OJAD audit). Nothing depends on remlang or Node; remlang is the reference.

Sources, from remlang's `assets/resources` and `docs/licenses`, with terms checked November 5, 2026 against each source's own files and sites (not legal advice; details and what each asks in `native/crates/packs/japanese/CREDITS.md`). The app is proprietary, so share-alike data ships as separate data files under its own terms, credited in About, never merged into code:

| Source | Use | Terms | Size in remlang |
|---|---|---|---|
| JMdict, KANJIDIC2, KRADFILE (EDRDG, via jmdict-simplified 3.6.2; JMnedict not used) | dictionary, kanji, radicals | CC BY-SA 4.0 under the EDRDG licence: commercial use allowed, the app needn't be open source; acknowledged on an About screen with links to the licence | 421 MB of JSON |
| UniDic CWJ 3.1.1 | main pitch source | BSD-3-Clause (offered as GPL, LGPL or BSD) | 223 MB (only accents used) |
| Kanjium | pitch fallback | CC BY-SA 4.0, with the attribution text its README asks for | 3 MB |
| animCJK `svgsJa`, `svgsJaKana` (credits KanjiVG) | stroke order, 5,753 characters and 177 kana | Arphic Public License (kanji SVGs: ship the licence text, note the change, keep the derived strokes freely available), LGPL-3.0 (kana) | 43 MB with its other files |
| Tatoeba (JMdict's sense-linked examples) | example sentences | CC BY 2.0 FR | in JMdict's examples file |
| TUBELEX `tubelex-ja-310.tsv` | word frequency | BSD-3-Clause (the repository's LICENSE covers its frequency lists; its Hugging Face models say the same) | 22 MB |

The pack built from them is 48.3 MB (`native/crates/packs/japanese/PROVENANCE.md`).

remlang's Tobira decklists (`assets/decklists/tobira-1`, `tobira-2`) come from *TOBIRA Beginning Japanese* 1 and 2 (Kurosio Publishers, 2021–; lessons 1–10 and 11–20), transcribed into `~/Programming/anki-japanese-deck` and linked to JMdict entries. Each row has the word, the book's English gloss (`english`, `sourceDefinitions`), its part-of-speech heading (`sourceTag`), and its lesson. Whether they can ship (checked November 4, 2026; not legal advice):

- **The words themselves are free to use.** Single words and short phrases aren't protected by copyright (US: 37 CFR 202.1(a)).
- **The list as a whole may be protected.** A compilation's original selection and arrangement can be (US: *Feist v. Rural*, 1991, and 17 U.S.C. §103; Japan: Copyright Act Article 12). For a vocabulary list that protection is thin, but a full per-lesson copy is the case it covers.
- **The book's English glosses are the publisher's wording.** That is the part closest to copying the book.
- **Kurosio's terms weren't found.** No official vocabulary download or terms page turned up; the TOBIRA site offers workbook answer sheets.
- **What's known in practice:** AnkiWeb takes down shared decks on copyright holders' reports. Community opinion, not a ruling, puts the risk in copied explanations, examples and the textbook's order, not in the words.

So the pack ships the **matcher**, not the book's lists: given a learner's own list (pasted, a TSV, an Anki export), it links each row to a dictionary entry and the senses it teaches ([Senses](#senses-a-word-grows-as-it-is-taught)) and makes a deck. Macklin's Tobira decks are imported into his vault this way. A shipped lesson-by-lesson mapping (JMdict ids per lesson, JMdict's glosses, no book wording) is lower risk but still copies the selection; it waits on Kurosio's permission, which would also allow the book's glosses.

## 4. The UI at scale

- **The map:** a skill's or unit's cards become one moon showing a count and a recall ring (the share of ready cards above the threshold), opened into single cards when the skill is focused and zoomed in past 1.2; a deck past 40 cards never opens on the map and links to the Cards tab instead.
- **The Cards tab** on the course page, beside Practice: a virtualized list of every card (`uniform_list`), searchable by any field, filtered by unit, deck, review kind and state (taught not started, new, learning, due, mastered, leech, suspended), sorted by due, unit, recall or lapses. Selecting a card shows it as the review does, with its reviews' schedules; bulk actions suspend, reset or move. A review past 8 lapses is a leech, suggested for the tutor to rework.
- **The dashboard:** counts only, as now (due, taught not started, this week), plus missed and leeches capped at five.
- **The review screen:** picks each review from the cache's due index when it's reached (`Library::next_memory`, unchanged in behaviour), never from a list.
- **The tutor:** `lesson_status` summarizes memory (counts by state and kind, the weakest units, leeches), never lists cards. `write_deck` writes or updates cards in bulk, by id, refusing duplicates of a card already in the vault and pointing to it.

## 5. Shared cards

A card's `id` from a pack is its identity across the vault. A word taught in two lessons is one card: the second deck lists it as `## [[jmdict-1358280]]` (a reference, not a copy), and the card counts in both lessons' memory. Its schedules stay with the deck that has its content; it is taught when either lesson teaches it. `write_deck` makes references, not copies, so Tobira, a reading course and the tutor's own additions share one 食べる.

## 6. How the tutor makes a course from lists

Macklin: "one missing element in this plan i think is ho the japanese course gets made, and the answer is it gets made by the tutor, so how does it use our deck lists? and the making of courses remain general without overindexing on japanese".

The [lesson pipeline](learn-pipeline.md) stays as it is: the same roles, stages and gates for every course. Lists are a kind of source, a deck builder joins the roles as the assignment builder did, and what is particular to a language comes from its pack, never from the pipeline.

**Lists are sources.** A list is any table of items the course should make memorable: vocabulary, kanji, anatomy terms, a history course's dates, chord names, an API's functions. It comes as a CSV, a Markdown table, a note or an Anki export.
- In `research`, the learner's own materials come first. A course that follows a textbook records it in `Research/Sources.md` as the course's spine (`follows: "[[Tobira I and II - Beginning Japanese.pdf]]"`), and each list beside it with its columns, row count and what each row is (`kind: list`).
- In `sources`, the learner is asked for lists the course would use and doesn't have, as for paid books today.
- A course with no list is unchanged: the curriculum writes its few cards itself, with `write_deck`.

**The curriculum plans from the spine.** Units follow the followed book's lessons, and each unit's content is its pages. A list whose rows are skills, not facts (a grammar index), becomes skill atoms through `write_atoms`, each with its pages as its reading. The curriculum also decides which lists become decks, split by unit, and hands each to the deck builder.

**The deck builder** (new role, `deck-builder`) turns one list into decks. It works in four steps, and never writes cards one by one through the model:
1. **Read the list.** `inspect_list` returns its columns, row count, sample rows, and anything odd: duplicate keys, empty cells, markers that recur in one column (the index's ＊), rows that look like a different kind.
2. **Clean, if needed.** Where a list needs fixing before import (rows that repeat, glosses that belong to different units), the deck builder writes a derived table under `Research/Lists/`, with a note saying what changed and why (for TOBIRA: the ＊ rule, the four repeated entries), and never edits the learner's file.
3. **Import.** `import_deck` maps columns to fields, the way Anki's CSV import does (and its file headers: `#columns`, `#deck column`, `#tags column`, `#separator`): which column is the front, which the unit (one deck per unit), which the page (`taught_in`), which the tags, and the deck's reviews. The app does the rows. `dry_run: true` reports what it would make (decks, cards, the vault's cards it would reference instead of copying, rows it couldn't read) before anything is written.
4. **Link, through the deck's pack.** With `pack:` set, the import calls the pack's linker for each row: candidates from the pack's data, a sure match taken. Uncertain rows come back in batches with their candidates; the deck builder picks one with a reason (remlang's LLM candidate selection, as in its TOBIRA import), or marks the card *Needs a sense*. A deck with no pack skips this step.

The gate: every list the curriculum assigned is imported, and the learner has seen the report (cards per unit, what is shared with other courses, what is marked *Needs a sense*) and a sample of cards from the first unit. The learner's comments go back to the deck builder.

**What a pack adds to the pipeline.** A pack registers, besides its review kinds and renderers:
- a **linker** for `import_deck`, and a **lookup** tool for the tutor and the deck builder (`lookup_word` in the Japanese pack);
- a **guide** given to the deck builder and the tutor when a deck uses the pack: for Japanese, which reviews a word or a kanji gets, that each lesson's senses are taught, not the entry, how readings and pitch are written, how kanji lists feed `stroke`. The pipeline's instructions say nothing about any language.

**In the teaching loop.** The tutor keeps decks current with `write_deck`: a reading or explainer that uses a known word in a new sense adds that sense; a word the learner looks up while reading can become a card if the learner says so; a leech is reworded, given an example or a mnemonic, or split.

**The same path for another subject.** An anatomy course that follows a textbook with a terms list gets units from its chapters, a deck per chapter imported with `taught_in` from its pages, and flip and cloze reviews, with no pack. A Chinese pack would bring its own linker, guide and tone reviews, through the same `import_deck`.

## Built

**Phase 1, November 4, 2026** (branch `t3/learn-decks`):
- `learn::deck`: deck notes read and written (cards, properties, `###` fields, references skipped, ids from headings in any script), reviews (`flip`, `type`, `cloze` with Anki's gaps; a pack's kind shown as flip), schedule notes and their lines, and `migration`. The scan reads decks and their schedules, and each card's review joins the lesson as a memory atom (`Atom::card`, `Atom::note_path`); the queue, map, dashboard and review screen are unchanged. A 10,000-card deck with two reviews each (20,000 memories) reads in well under a second.
- Rating a card writes its line in the schedule note; opening a card opens its deck; retiring a card removes its section.
- `write_deck` (the tutor's tool, after Anki's note types), and `write_atoms` sending new memories to it. The prompts' templates say memories are deck cards.
- `lesson_tool migrate-memories <vault> [--apply]`: a dry run, then the migration, then the vault read again to check every memory kept its title, question, answer, requirements and schedule. On a copy of Macklin's vault: 61 memories in three lessons into 19 decks, every one read back unchanged, and `lesson_tool check` reporting the same problems before and after.

**Not yet, from this phase's plan** (each done in phase 2, below): the `type` review's answer box, the monthly review logs, and a decision on the cache.

**Phase 2, November 5, 2026** (same branch): the model, the tutor's tools and the review screen first, then the three screens on that model ([Phase 2's screens](#phase-2s-screens)).

- **Phase 1's rest.**
  - **The `type` review's answer box:** the learner types the answer and presses Return. It is compared with the back's first field, ignoring case, spacing, full-width ASCII and Markdown's emphasis (`learn::typed`). A near miss (at most one character in five off) shows its difference: missing letters underlined, extra ones struck out. Then the learner rates it as any card.
  - **Monthly logs:** new lines go to `Review log 2026-11.md`. The old `Review log.md` is still read and never written, so the day's counts and the history are unchanged.
  - **The cache, measured, not built.** A test vault of 30,000 reviews (100 decks of 150 cards, two reviews each, every one scheduled) scans in 131 ms in the development build the daily app runs. The first measurement was 433 ms: 300 ms of it was the measure's prior, worked out again for each of 30,000 memories, so it is now worked out once. The queue takes 50 ms the first time (the lesson's order) and 3 ms after; counts by state take 2 ms. That is well under 300 ms, so there is no index in the support folder. `cargo test -p learn thirty_thousand -- --nocapture` prints the times.
- **`taught_in`** (`learn::taught`): a card's place or its deck's: an explainer's section (`[[Page.html#id]]`), a PDF's page (`[[Book.pdf#page=74]]`), a video's time (`&t=754`).
  - **An explainer** is past once its reading record's furthest line reaches the section's end, counted as a share of the page's reading time, or once the page is read.
  - **Anything else** is past once a content item for that file is marked done, or its skill is set aside as known ([since November 5](#taught-when-set-aside)), and its range reaches the page or time. The PDF viewer keeps no reading position Learn can see (its page is its tab's state), and the epub reader keeps a fraction and a chapter, not a page, so Mark done stands in for both.
  - A card with no place waits for its skill, as before. A card not yet taught isn't queued.
  - Taught cards start in taught order (page, time or section), after the lesson's other new items, within `new_per_day`.
- **The first look:** a taught card's first appearance shows every field (the hidden keys aside: `id`, `requires`, `taught_in`, `senses`, `needs_sense`, `list_gloss`, `tags`, `stages`), then Continue.
  - It writes `seen=` on the schedule line, with no FSRS state, and a `first look` line in the log, which counts as new.
  - The first review follows ten minutes later, last in the queue, or the next day. Its log line isn't a "first review", so a card counts as new once.
- **Stages:** the first review starts at once, `stroke` after `production`, and the rest once the first review has 3 days' stability. `stages:`, a deck's or the lesson's, overrides them: `- { review: production, after: recognition, stability: 3 }`, where `after` is `start`, a review of the card, or a place.
  - Two reviews of one card are never shown the same day, except a miss coming back.
- **Senses:** `senses:` on a card, `{ sense, gloss, example, taught_in }`, one per line under the key.
  - Senses taught with the card are on its first review's back. A later one has its own review, `sense <key>` (the example on its front, the word marked, else the word), which waits for the word's first review. Once its stability reaches the `sense` stage's (3 days), it joins the first review's back, the newest marked *(new)*. Nothing resets.
  - A later deck adds a sense by a reference, `## [[id]]` with `senses:` under it. A reference with senses teaches those senses at its place; one without senses teaches the card itself (a decision made here: a reference that adds a sense presumes the word is known).
  - `list_gloss` is kept and not shown, except on a card marked `needs_sense: true` with no sense yet.
- **Shared cards:** a reference counts in both lessons (`LessonData::shared`, `Library::cards`). The schedules stay with the deck that has the content, and the card is taught when either deck's place is reached.
- **Limits as settings** (`learn::settings`):
  - `Learning/Settings.md` holds the limits across lessons (30 and 300 by default; `DAILY_NEW` and `DAILY_REVIEWS` are now those defaults).
  - The lesson note holds its own limits, which follow its minutes a day while they are the default, plus `review_limits:` (a review's own caps) and `stages:`.
  - `set_by: { new_per_day: you }` records who set what. New lessons write `set_by: {}`. In an older note, a number that isn't what its minutes a day give counts as set by you.
- **`set_limits`** (tutor only, after Anki's deck options): it sets any of these for the lesson, all lessons, or a deck, with a one-line `reason` in the lesson's log (`- … · settings · new_per_day 15 · set by the tutor · reason`, never counted as a review). Its description and the tutor's prompt say it is used only when the learner asks. `lesson_status` names a strain (taught cards over three days of the new limit, reviews due over the day's), and the tutor proposes a change.
- **`lesson_status`'s memory** is counts, never a list of cards: by state (new, taught not started, learning, due, mastered, suspended, leeches, needing a sense) and by review, the three weakest decks, at most five leeches, and shared cards. It still lists memories in notes of their own (from before decks), up to 30.
- **`write_deck`** takes `taught_in` (a deck's, a card's), `senses`, `needs_sense`, and `ref` (a reference to another deck's card, with the senses this deck teaches). A new card whose id is another deck's is refused, pointing to that card. A card needs a skill or a place.
- **Suspend, reset, move** (`LessonData::suspend_card`, `reset_card`, `move_card`; each returns the notes to write). Suspended is `suspended=yes` on every review's line. Reset removes the card's lines (the log keeps its history). Move takes the section and its lines to another deck.
- **Leeches:** more than 8 lapses (`learn::cards::LEECH_LAPSES`).

**The screens' model** (all in `crates/learn`):
- **The Cards tab:** `Library::cards(li, &Scheduler, now, &CardQuery) -> CardList`, where `CardQuery { text, deck, unit, review, skill, filter: Option<CardFilter>, sort: CardSort }`, `CardFilter::{State(CardState), Leech, NeedsSense}` and `CardSort::{Due, Unit, Recall, Lapses}`. A `CardList` has `rows: Vec<CardRow>` (lesson, deck, id, heading, shared, needs_sense, `reviews: Vec<ReviewRow>` with atom, review, state, due, recall, lapses and reps) and `counts: StateCounts`. Also `LessonData::card_state(&Scheduler, ai, now) -> CardState`, `card_counts(..) -> StateCounts`, `Deck::first_look(&Card, sense)` (a card shown as Markdown), and the bulk actions above.
- **The map's moons:** `LessonData::card_groups(&Scheduler, now) -> Vec<CardGroup>`, one group per skill the cards require (`GroupKey::Skill(atom)`), else per deck (`GroupKey::Deck(path)`). Each has its card and review counts, `ready`, `above` (at the lesson's threshold) and `ring()`, and `counts`.
- **The settings screens:** read `Library::settings` (`Settings { new_per_day, reviews_per_day }`, each a `Setting { value, set_by }`), `Lesson::{new_per_day, reviews_per_day, review_limits, stages}` with `Lesson::set_by(name) -> SetBy` (`label()`: default, set by you, set by the tutor) and `Lesson::default_limits()`, and a deck's `stages` and `review_limits`. Write with `settings::apply(text, &[Change], SetBy::You, defaults)` on the lesson note, the deck, or `settings::path()` (`settings::new_note()` when it doesn't exist yet). `Change::{NewPerDay, ReviewsPerDay, ReviewLimit, Stage}`, where `None` puts a value back to its default. When the learner changes a lesson's minutes a day, its default limits follow by themselves.
- **The dashboard:** `MemorySummary` gains `taught_not_started` and `leeches` (at most five).

<a id="phase-2s-screens"></a>**Phase 2's screens, November 5, 2026** (same branch; `applets/chat/src/learn`: `cards_view.rs`, `settings_view.rs`, `course_page.rs`, `graph_view.rs`, `lesson_view.rs`):
- **The Cards tab** on the course page, after Practice, its count the lesson's cards. Every card in a virtualized list (`uniform_list`, 46 pt rows, in a view of its own so a scroll redraws only the rows). A search over any field (heading, id, properties, `###` fields), selects for unit, deck and review, chips for each state with its count (taught not started, new, learning, due, mastered, leeches, suspended, needs a sense; empty ones hidden), and Due, Unit, Recall and Lapses sorts. A card clicked shows beside the list (below it under 940 pt) as its first look draws it (`Deck::first_look`), then each review: its state, due, stability, difficulty, reps, lapses, and its stage (open, or what it waits for: its place, or another review's stability). Its actions: Suspend or Unsuspend, Reset, Move to deck, Recall now, the deck's note. Ticked cards (a box a row, and one for every card shown) are suspended, unsuspended, reset (asked once more) or moved at once. Writes go through `suspend_card`, `reset_card` and `move_card`, several cards' changes to one note chained, then the pane's merged writer, as a review's are; suspend and reset show at once, a move after the scan.
- **The map's moons of cards** (`learn::map`: `MapKind::Cards`, `MapNode::group`, keyed as `card_groups` keys them). A skill's cards are one moon of that skill, its count in the circle and its ring the share of ready reviews at the bar; a deck's cards that wait for no skill are one moon of the skill that teaches the deck's first card (`LessonData::card_home`: the skill whose content item covers its `taught_in`, as the gating decides; November 5, 2026, after Macklin's TOBIRA course drew its 88 decks as one tower above the first column), and only a deck taught where no content reaches is a node above the lesson's first column. The Cards tab's unit filter uses the same home. With its skill (or itself, or one of its cards) selected and the zoom past 1.2, a group of at most 40 cards opens into its cards around the skill, and closes below 1.1 (so a following camera doesn't flicker it). A bigger group never opens; its card says so, and Open in Cards (or a double click) goes to the Cards tab filtered to its skill (`CardQuery::skill`) or deck. A selected card that isn't drawn one by one is placed, and its card shown, by its moon. Card atoms are no longer moons of their own, so a 10,000-card skill is one node.
- **The Settings tab** on the course page, last. *This lesson:* new cards and reviews a day (steppers, the default from its time a day said beside them), each review's own caps (new and reviews, none until added), and when each review starts (with the card, or after another review at so many days' stability); each value or section with who set it (default, set by you, set by the tutor) and Reset to default. A deck's own stages and caps are listed, not edited (they win over the lesson's). *All lessons:* Learn's new cards and reviews a day, in `Learning/Settings.md` (made from `settings::new_note()` the first time). Every change is `settings::apply(.., SetBy::You, ..)`; the library takes the new values at once. Learn had no settings of its own, so the tab is where they live.
- **The dashboard:** Home's rail gains Memory: due today, taught not started, coming back this week, missed last time and leeches (shown as 5+ past five), counts only; due, taught not started and leeches open the Cards tab filtered to them.
- **Kept per minute:** the listing, the lesson's card count, its grade (the header's) and the map's groups are worked out again only when the library, the day's reviews, the tab's writes or the minute change. A lesson of 20,000 cards waiting for their skill took 22 ms a frame for the header's grade alone (each card asks whether its skill is begun).
- **Measured** (the Learn check's last deck step: a deck of 10,000 cards, two reviews each, every one scheduled, in the check's lesson; the development build): read in 360 ms; every card listed in 8.5 ms, a search 6.5 ms, a state filter 6.4 ms; a wheel turn on the list handled and drawn in 16.1 ms median (39.1 worst of 40; the course page's render 2.5 ms of it, down from 43 ms and 24 ms before the grade was kept and the rows were their own view); the map with the 10,000-card moon drawn in 15.5 ms median. `cargo test -p learn thirty_thousand -- --nocapture` prints the model's times on 30,000 reviews: every card 9 ms, a search 8.5 ms (it was 50 ms before matching folded case only where a field has capitals, once a card), the map's groups 10 ms, the map 2.5 ms.

Tests: `cargo test -p learn`, 175 pass (the map gathering cards into one node, the skill filter, untaught cards listed by deck); the Learn check, 328 pass and 0 fail, 17 of them these screens (`check_cards.rs`; pictures `cards-tab`, `cards-tab-selected`, `map-moon`, `map-moon-open`, `learn-settings`).

**Not in phase 2:**
- A sort by deck order within a unit, and the list's columns resized: fixed widths.
- Editing a deck's own stages and caps on a screen: they are read-only on the Settings tab.
- A group opened on the map shows its cards as one moon each, not each review.
- Reading positions in PDFs, books and videos: Mark done stands in until the viewers keep them.
- The first look shows fields as Markdown; a pack's renderers (furigana, pitch, stroke order) come with the pack. A card's audio plays there and on reviews since November 5 ([Card audio](#card-audio)).
- `review_limits` count a review as new on its first rating today (or its first look). A card reviewed twice today counts once.

**Phase 3, lists in the pipeline, November 5, 2026** (same branch), tested on a course with no pack:
- **Reading lists** (`learn::list`): CSV and TSV (RFC 4180 quoting, any separator), Markdown tables in a note (`\|` and `[[Note|alias]]` kept in a cell; every table with the first's columns), and Anki's text exports with its file headers (`#separator`, `#columns`, `#deck column`, `#tags column`, `#deck`, `#tags`, `#html`; others reported as not used). A CSV's first row names its columns; a file with Anki's headers and no `#columns` has them numbered.
- **`inspect_list`:** the format, each column (filled, empty, distinct, a few values, a unit-like column's values with counts), five sample rows, and the oddities: duplicate keys, rows with no key, a marker recurring at the start or end of one column's cells (sentence punctuation isn't one), and rows of a different kind (one cell filled, text in a column of numbers, a key far longer than the others or with several words where most have one, more cells than columns).
- **`import_deck`** (`learn::list::import::plan`, after Anki's CSV import): `heading`, `fields` (deck field → column, by name or number), `unit_column` with a `deck` name holding `{unit}`, `taught_in_column` and a `taught_in` template (`[[Book.pdf#page={Page+8}]]`), `tags_column`, `id_column`, `list_gloss`, `reviews` and `requires` as `write_deck` takes them, `pack`, `derived_from`, `dry_run`.
  - The dry run and the import are the same plan; only the import writes it. Its report: cards per deck, references, repeats, renamed headings, rows not imported and why, links through a pack, *Needs a sense*, and the first deck's first five cards.
  - Cards are written as `write_deck` writes them (`learn::deck`'s `new_note`, `with_card`, `with_reference`; the same rule for properties and `###` fields). A row whose id is a card elsewhere in the vault becomes `## [[id]]` with its place; a row repeating an earlier unit's item references that card; a repeat in the same deck is reported and skipped. A heading another atom of the lesson has is numbered (`sacrum (2)`). Importing again updates the same cards by id and changes nothing else.
  - It writes only inside the lesson's folder (its decks and `Research/Lists/<list> import.md`) and refuses to overwrite the list.
- **Packs** (`learn::pack`): `Pack` (`id`, `name`, `linker`, `guide`, `review_kinds`), `Linker` (`link(&Row) -> Link`: `Sure(Entry)`, `Uncertain { reason, candidates }`, `NoMatch`; `entry(id, senses, &Row)` to fill a chosen candidate), and the app's `Registry` (`pack::register`, `pack::registry()`). `learn` doesn't depend on any pack. A sure link gives the card the entry's id, senses and empty fields; an uncertain row is written marked *Needs a sense* and returned in batches of 20 with its candidates; no match is marked *Needs a sense*.
- **`resolve_links`:** each choice an entry, its senses and a reason, or `needs_sense: true`. The card takes the entry's id (refused once it has been reviewed), or becomes a reference when that entry is a card elsewhere. Choices are kept in the record, so a re-import keeps them. Without choices it lists the next batch.
- **The record and the gate** (`learn::list::record`): the record keeps the list, the learner's list it was cleaned from, the list's SHA-256, the decks, the pending rows, the choices, the report, the sample (quoted, so its headings stay inside it), the call, and when the learner saw it, with their comments. The curriculum assigns lists in `Research/Curriculum.md`'s `## Decks` section; `import_report` shows a list's report and sample, or every assigned list's state, and, from the tutor, `seen: true` records that the learner has seen it. `set_stage` refuses to leave `curriculum` until every assigned list is imported, its links chosen and its report seen since its last import.
- **The `deck-builder` role** (`prompts/src/deck-builder.md`): read, clean (a copy under `Research/Lists/` with a note on what changed, never the learner's file), import after a dry run, link. The researcher records the learner's own materials first, `follows:` as the course's spine and `## Lists` with `kind: list`; the curriculum plans units from the spine, turns lists of skills into skill atoms and lists of facts into a `## Decks` line each; the tutor starts a deck builder per list and shows the learner each report. None of it names a language.

Tests: `cargo test -p learn`, 175 pass (17 of them for lists, packs and the role); the Learn check's list section (`check_lists.rs`), 16 pass.

**Not in phase 3:**
- Wiring the Japanese pack to `learn::pack` (its `Pack::link` takes the pack's own row) and its guide: the app registers packs, and none is registered yet.
- `lesson_status` doesn't show the gate; `import_report` without `list` and `set_stage`'s refusal do.
- The rule for a short field (a property) or a long one (a section) is written twice, in `write_deck` and in the import (`list::import::set_field`), until `write_deck` uses the import's.

**Phase 4, the Japanese pack's data, November 5, 2026** (`native/crates/packs/japanese`, package `pack_japanese`, no gpui and nothing from the app):
- The pack builder (`cargo run --release -p pack_japanese --example build_pack -- <remlang resources> [out]`), a port of remlang's Japanese seed with its pitch merge, hardening and audit; it reads only the source files it is given. One 48.3 MB file in the support folder (`<support>/packs/japanese/japanese.pack`, `pack_japanese::default_path()`), built in 8.3 s, recording every source's version and SHA-256. Two fixes to remlang's merge: UniDic's quoted multi-accent rows (about 150,000) are read, and Kanjium's accents written with a part of speech kept.
- `Pack`: opened in under half a millisecond (mapped), `lookup` by kanji, kana or romaji (jmdict-simplified's shape with `pitch` and `frequencyRank`; 0.3 ms from disk, 4 µs again), `kanji` (KANJIDIC2, KRADFILE, animCJK strokes for kanji and kana), `examples` (JMdict's for the sense, else sentences with the word), `link` (the list linker: `Sure` with senses, `Uncertain` with candidates and a reason, `NoMatch`; never every sense of a many-sense entry), and kana and pitch helpers (morae, romaji as typed, patterns and levels).
- On Macklin's TOBIRA lists, 81–84% of glossed rows link sure; against remlang's links, the same entry for 99.4% of sure links and the same senses for 88% of rows where remlang named senses (`examples/evaluate_links.rs`; numbers in PROVENANCE.md).
- Not yet (each done in the next paragraph): review kinds, renderers, `lookup_word`, the guide and the import's use of the linker. Still not: Japanese Tatoeba beyond JMdict's examples (remlang has none; `--tatoeba` takes an export); deinflection in `lookup` (食べました finds nothing).

<a id="japanese-in-learn"></a>**Phase 4, the Japanese pack in Learn, November 5, 2026** (`crates/packs/japanese_learn`, package `learn_japanese`, no gpui; `applets/chat/src/learn/kinds.rs` and `packs/`):
- **The registry** ([How a pack adds them](#the-registry)): review kinds and field renderers by name, asked by the review screen, the first look and the Cards tab. A deck's review sides are now kept as fields (`learn::deck::Sides`, `CardRef::front` and `back`), so a renderer draws its field and the rest stays Markdown. Learn's core names no subject.
- **The pack registered at start:** `packs::install` registers the kinds and renderers, and, when `<support>/packs/japanese/japanese.pack` exists, `learn_japanese::install` opens it and registers `learn::pack`'s `Pack` and `Linker` (`learn` doesn't depend on the pack). Without the file nothing fails: the linker, `lookup_word` and stroke counts aren't there, the stroke review shows as a flip card with the command that builds the file, and the pack's `import_deck` is refused naming the packs the app has.
- **The linker in `import_deck`:** a sure row becomes a card with `id: jmdict-N`, its senses in JMdict's wording (`{ sense: 0, gloss: "to eat" }`), and the `reading` and `pitch` the row leaves empty (the matched form's reading; its accents, `pitch: 2`, several as `0, 2`); an uncertain row is pending with its candidates (`箸【はし】`, every sense with its gloss, the ones the gloss picked) for `resolve_links`; `list_gloss` is kept. A one-character row in a deck with a `kanji`, `on` or `kun` field links to KANJIDIC2 instead (`id: kanji-食`, its meanings, readings and stroke count).
- **The guide** (`learn_japanese::GUIDE`, `guide.md`): a word's card and reviews (recognition, reading, production, pitch, pitch-listen), senses taught per lesson, readings in hiragana and pitch as the mora the pitch falls after, a kanji's card and how kanji lists feed `stroke`, and how to import a list through the pack. It reaches the agents through general hooks: `learn::pack::ids_in_lesson` finds the packs a lesson uses (its decks' `pack:`, or `pack: <id>` on a `## Decks` line of its curriculum); `start_agent` adds those packs' guides to a deck builder's task (and any agent's whose task names `pack: <id>`); `lesson_status` ends with them for the tutor, and the lesson's context names them. The prompts say the app adds the guide; none names a language.
- **`write_deck` takes `pack`**, writing it on the deck and allowing its review kinds (a pack's kind on a deck without it is refused, naming the kinds allowed).
- **`lookup_word`** (the tutor's and the deck builder's; offered only while the pack's data is installed: the tool host leaves it out of a session's tools and refuses a call): a word in kanji, kana or romaji, its entries as jmdict-simplified's JSON with `pitch`, `frequencyRank` and `cardId`; `examples_for_sense` adds one sense's sentences, `kanji: true` KANJIDIC2's data for each kanji (without the stroke outlines); unknown keys are refused naming the ones it takes.
- **`reading`:** the word shown, its kana typed; romaji turns into kana as typed (`romaji_to_kana_typing` on each change). Return grades it against the card's readings, katakana and hiragana alike: right is Good, Easy within 4 s; a near miss (one mora off in a word of three or more: a long vowel, a small っ) Hard; else Again. I don't know gives Again.
- **`pitch`:** the word, then its reading as morae to click (the one the pitch falls after) or No fall (heiban); keys 1–9 and 0. Graded against every accent the card gives; then the learner's graph beside the right one.
- **`pitch-listen`:** the reading with the particle が sung on the card's accent and up to two others that sound different with the particle (`grade::choices`: たべる gets 0, 1 and 2), each played by its button or keys 1–3, then picked. **Audio, investigated:** the app's voice (`tts`, Paradee v2g) is an English voice with no Japanese reading and no accent to choose. But its model predicts a pitch curve and then follows it, so `tts::native::Engine::synth_tuned` lets a caller replace the curve: each mora goes in as IPA (the voice's phoneme set has ɯ, ɾ, ɕ, ʨ, ʦ, ɸ, ɴ; `learn_japanese::voice::ipa`), its frames are sung high or low as the accent's levels say, about four semitones apart around the voice's own pitch, with a 40 ms glide. Every choice is the same voice on a different curve, so the timbre never gives the answer away. Measured, not listened to: on たべる, each mora's pitch (autocorrelation, `voice::measure`) is nearer its level's than the other's for all three accents (for heiban 175, 205 and 207 Hz against 166 and 207; atamadaka 198, 169, 167). The vowels and consonants keep an English voice's colour, which Macklin should judge by ear; the highs and lows are what the review asks about. They are sung off the UI thread when the review shows and played through `tts::Speaker::play_samples` (new: audio made elsewhere, played as is).
- **Ratings with the learner's override:** a kind's view suggests a rating; the review screen shows it first (primary), Return takes it, 1–4 or a click choose another, and only the chosen one is written.
- **Field renderers:** furigana (the word with each kanji run's reading over it, aligned by the kana around it: `learn_japanese::furigana`; on a front the word alone), the pitch graph (a dot a mora, high or low, joined by lines, the particle hollow; every accent of the card, each named), and each kanji's stroke count (the card's `strokes`, else the pack's). They draw on the review's back, the first look and the Cards tab's card.
- **The deck note in the note editor** is still plain Markdown: the editor has no hook for a note's own renderers (a property block under a heading is the open item from phase 1).
- **The `stroke` kind** (the stroke agent's work, [below](#stroke-review)) is registered with the others: `stroke::kind::Stroke` and the stroke-order field `StrokeOrderField`.

Tests: `cargo test -p learn`, 176 pass (one new: a lesson's packs from its decks and curriculum, and their guides); `cargo test -p learn_japanese`, 11 (the linker's entries, kanji rows, `lookup_word` and its refusals, furigana, the reviews' grading and choices, morae in the voice's phonemes) and 1 ignored (`cargo test --release -p learn_japanese -- --ignored` sings たべる on three accents and measures them); `cargo test -p pack_japanese`, 34 and 7 (the fixture is now `pack_japanese::fixture`, with eleven more common words and 十). The Learn check's Japanese section (`check_japanese.rs`), 28 checks with real keys, clicks and drags, on the fixture pack built into the check's support folder (the real file is used when it is there): `lookup_word` through the fake Claude (romaji, a sense's examples, kanji, a refused key); `write_deck` with `pack: japanese` (and refused without it); `lesson_status` ending with the guide; 食べる's first look with furigana, the pitch graph, its stroke count and stroke order (`ja-first-look`); `reading` typed as `taberu` and turned into たべる, graded right, rated Hard over the suggestion (`ja-reading`); `pitch` answered by a click on た, wrong, both graphs shown, Again taken with Return (`ja-pitch`); `pitch-listen`'s three readings sung and measured, played by click and key, the right one picked (`ja-pitch-listen`); `stroke` on 十, the vertical stroke drawn first refused as out of order, then both drawn in order along their medians, graded Hard (`ja-stroke`); `import_deck` with `pack: japanese` on a made-up list of 12 common words (10 sure with JMdict ids, senses, readings and pitch; 食べる kept as the card already there; する and はし without a gloss uncertain) and `resolve_links` choosing them. The whole Learn check: 356 pass, 0 fail. The pack is installed before any chat starts, as at app start: a first run that installed it later failed every tool call after it (the tutor's session, started without `lookup_word`, waited on it), and a second failed only the 20,000-review wheel timing (41 ms median at a load average of 30 from other builds; it passed in the other runs).

<a id="stroke-review"></a>**Phase 4, the `stroke` review, November 5, 2026** (the grading in `pack_japanese::stroke`, no gpui; the views in `applets/chat/src/learn/packs/japanese/stroke.rs` and `stroke/`):
- **Matching** follows Hanzi Writer's quiz (its behaviour, not its code) and remlang's `stroke-canvas` checks. A drawn stroke, in animCJK's 1024 box, is judged against the next one: its mean distance from the median (120 units), its start and end near the median's (220), its way (each drawn segment's best cosine with the median's, on average above zero), its shape (the Fréchet distance of the two curves resampled, centred and scaled, within ±11° of rotation, at most 0.45, or 40 box units for a short stroke such as a dot), and its length (0.4 to 3 times). A stroke that fits only reversed is *drawn the wrong way*; one that fits a later stroke, or fits the next one less well than a later one (then judged stricter, as Hanzi Writer does), is *wrong order*; otherwise the first test it fails names the miss (place, ends, shape, length). A tap isn't a stroke.
- **The quiz** (`Quiz`): two misses on a stroke show it as a hint, again on each later miss; Undo takes back the last right stroke, its mistakes still counted; Give up ends it. The grade: given up Again, any mistake or hint Hard, clean Good, clean within 2 s plus 1.2 s a stroke Easy. The learner can grade otherwise.
- **The review** (`StrokeReview`): the card's front above (its front fields with the characters to write blanked, else a kanji's meanings and readings), a 300 pt box with a faint grid, the ink (its own view, so a pointer move redraws only it), a right stroke snapping to its outline, filled as the font draws it, a wrong one shaking red and fading with the miss said under the box, the hint written in the accent colour and left faint, Give up writing the character. A word's characters are written in turn on a clear box, one grade for them all. Keys: ⌘Z or Backspace undo.
- **In Learn's registry** (`stroke/kind.rs`): the `stroke` kind writes the card's `character` field, else its word's kanji, else its kana, from the pack's data; without the data, or with a character the pack has no strokes for, the review is a flip card saying why. When the drawing ends it hands the review screen the app's grade and a line ("2 mistakes, 1 hint · 5.8 s"); the screen's four ratings let the learner choose another. On its own, `StrokeReview` shows its own grade buttons instead (1–4, Space or Return for the app's). `StrokeOrderField` draws each kanji's strokes numbered (`stroke_order`, still) on the back, the first look and the Cards tab.
- **The stroke-order animation** (`StrokeOrder`): each stroke revealed along its median as animCJK does (the outline cut where its points' nearest median point passes the brush, so no clip mask is needed), Hanzi Writer's timing ((length + 600) / 3 ms a stroke, 0.25 s between), the strokes to come faint, stroke numbers and Replay optional. Reduced motion shows the strokes at once and drops the shake.
- **Measured.** Over all 5,737 characters in the pack (`cargo run --release -p pack_japanese --example stroke_check`): every stroke drawn along its own median, 25 units off and wobbling 12, is right (63,636 of 63,637; a 巌 tick is "too long"), 96.6% drawn 60 units off and wobbling 20, every stroke over 150 units drawn reversed is backwards, the next stroke drawn in its place passes 3 times in 57,900, and a far character's stroke of the same number 4.4% of the time. Judging a stroke takes 0.012 ms median (0.08 worst, release); in the development build, in a window never shown, 0.04–0.1 ms, and a pointer move while drawing is handled and drawn in 0.1–0.4 ms median (1.5 worst of 1,407; the scene built, not presented).
- Tests: `cargo test -p pack_japanese`, 34 unit tests (14 of them strokes: 一, 十, 人, 口 and 三 with animCJK's medians, sloppy, reversed, out of order, wrong shape, place and length, taps, hints, grades of a character and a word, undo, the reveal and the timeline) and 7 on the fixture pack. The views were driven through real pointer and key events in a window never shown, by a scratch harness that compiles these files outside the app (12 checks: an order mistake, the hint, Hard over two mistakes and Good chosen with 3, ⌘Z, backwards, Space for the app's grade, Easy, Give up's Again, the animation playing, 日本 in turn with the host's callback; pictures of each state), and `stroke/kind.rs`'s 2 tests (what is written, the front blanked). The Learn check draws one on the review screen too (`ja-stroke`).
- Not yet: the animated `StrokeOrder` on a first look or the Cards tab needs those screens to keep a view per card (a field renderer draws an element, so the field is still). Pen pressure (the ink is one width) and the drawing crate's perfect-freehand ink, which would need `canvas_core` in `applet_chat`. animCJK splits a few self-crossing strokes (あ's third) into two outlines with one median, so their reveal can show a part early where the stroke crosses itself.

<a id="phase-5"></a>**Phase 5, Macklin's Japanese course, November 5, 2026** (same branch). The course was made the way the tutor makes one, by playing the pipeline's roles in order (researcher, then the tutor's stages, curriculum, deck builder) through Learn's real tool handlers, with nothing particular to Japanese in the app outside the pack. The rows of his lists stay in his vault: none are in this repository.
- **A headless tool runner:** `notolibra-native --learn-tools <vault> [--as <role>] [--read-only] <calls.jsonl | ->` (`crates/app/src/learn_tools_run.rs`; native/README.md → Learn applet). One call a line, run through `app_tools::host::run` as a chat's call is, with no window, engine or model. A call acts as the tutor unless it names a role, so tutor-only tools refuse an agent (`learn_tools::set_headless_role`); `--read-only` refuses changes; `start_lesson` makes a lesson's folder and note as New lesson does, without a tutor chat.
- **The course,** `Learning/Japanese with TOBIRA` (30 minutes a day, the limits left at their defaults: 10 new and 100 reviews a day):
  - *Research:* `Research/Sources.md` with both books as `follows:`, each lesson's printed and PDF pages, vocabulary and kanji pages read from the books' contents pages (Beginning II's PDF page is its printed page plus 384, Intermediate's plus 2; each Beginning lesson's vocabulary starts three pages in), and the 8 lists under `## Lists` (`kind: list`, from `inspect_list`). Sources and ingest had nothing to do: everything is in the vault, read in place.
  - *Curriculum:* 29 units (Beginning lessons 0–20, Intermediate 1–8), 392 skills through `write_atoms`: per lesson its conversations and words (its pages up to the grammar notes; Intermediate's with its vocabulary booklet pages), a skill per grammar item at its page (356 rows, 21 joined where the Beginning index lists one point twice, as `(V-te) X` and `〜てX` or under two categories), and its can-do tasks (the practice pages), each lesson requiring the one before. `## Decks` assigns the 6 word and kanji lists; grading 30% assignments, 20% checks, 40% memory, 10% capstone (Intermediate's Unit 3 project).
  - *Deck builder:* 5 cleaned copies under `Research/Lists/`, each with a note saying what changed: the vocabulary split into a row per word and lesson (9 two-lesson words by the index's ＊, 4 by remlang's per-lesson lists, 5 repeated entries dropped, 4 words the index broke across a line joined; 1,481 rows to 1,489), the Beginning kanji words with each kanji's page and glosses from the vocabulary (2,105 to 1,585, a word under two kanji once), the Intermediate kanji words with glosses joined from the vocabulary lists, and the Intermediate kanji split into those to write and to read. Then 7 imports with `pack: japanese`, each a dry run first, in an order that lets later lists reference earlier cards, and every uncertain row chosen with `resolve_links` (27 batches; remlang's links carried over where reading, kanji and gloss agree).
  - *Numbers:* 88 decks, 3,325 cards (2,743 words, 582 kanji), 1,531 references, 10,961 reviews (recognition 3,325, production 2,343, reading 2,267, pitch and pitch-listen 1,264 each, stroke 435, later senses 63). Of 4,879 rows linked: 4,120 sure, 539 uncertain (504 chosen, 35 marked *Needs a sense*), 220 with no match; 222 cards need a sense. Every row is a card, a reference or a reported repeat.
  - *The gate:* the import reports wait for Macklin (`import_report`; the stage is held at curriculum until he has seen them). `lesson_tool check` reports only that no skill has a question pool yet, the next stage's work. The four lessons scan in 228 ms.
- **Fixed on the way** (each found by making the course):
  - `resolve_links` chose by heading before id, so a waiting row whose id was another card's heading (the second する) changed the first card's senses; now id first, waiting cards first, and two rows chosen as one entry in one call make one card and a reference.
  - A content item reached every page before its last, so a unit's vocabulary booklet at the back of the book taught the whole book; now the items whose ranges cover a page decide, and a page none covers is reached by any item past it.
  - A review other than the first got no senses, so production's front was the word it asks for; `word` on a back wasn't the heading; a review with an empty side (644 words have no pitch) or that shows what it asks (a kana word's reading) was still scheduled. Now the senses stand for `meaning` on any review, `word` (and a deck's first field no card has) is the heading, and such reviews aren't made, as Anki makes no card from a template side that comes out empty.
  - A flow map split its lists at their commas (`{ back: [reading, meaning] }`, the guide's own form).
  - The map's layout compared names with two allocations in its sort: this lesson took 25 s to order (the queue, the course page); now 0.6 s for the whole check.
  - `lesson_status` listed all 392 skills (144 KB); a course of more than 40 lists those begun and the next 20, `skill_offset` and `skill_limit` page the rest.
  - `import_report` gave only the import's report; it now adds the choices since and the cards still needing a sense. A CSV list named without its extension is found. The gate counts every copy a list was cleaned into.
  - `write_atoms`' title refusal names the 80-character limit. `lesson_tool check` no longer asks cards for a sequence place or a skill when they have a place, finds a link by file name anywhere in the vault, and `lesson_tool time` times the scan.
- **Migrated:** the vault's 61 memory atoms into 19 decks, every one read back unchanged, `lesson_tool check` the same before and after (11, 10 and 30 problems). The Learning folder was backed up first (`~/Documents/learning-backup-2026-11-05.tgz`).
- **Left:** the question pools, checks and the workbooks' assignments (the questions stage); the course page shows one unit until assignments close units; kanji cards whose heading a word has are numbered (`一 (2)`); *Needs a sense* on 222 cards for the tutor to propose and Macklin to confirm; `どっち` is one card with `どちら` (one JMdict entry).

Tests: `cargo test -p learn`, 180 pass (new: back matter teaching its own pages, a choice finding the waiting card, the gate with two copies, production's senses and the reviews not made, flow maps' lists); `learn_japanese` 11 (1 ignored), `pack_japanese` 34 and 7.

<a id="course-lag"></a>**The course open in Learn, November 5, 2026** (Macklin: "the app is really laggy while the japanese course is open in learn applet"; native/README.md → Learn applet → Learn's responsiveness with a big course). Measured on a copy of the course in a hidden window (`NOTOLIBRA_LEARN_PERF`), release build (the development build, which the daily app is, below): a pointer move over the course page took 256 ms a frame (p95), a wheel turn 256 ms, the page 1.1 s to show and Units 0.7 s; a map zoom 63 ms. Nothing redrew while idle: the cost was each frame the course page or map was built, and hover styles, the scrollbar's fade and wheel turns build it, so the whole app stalled while the pointer moved over Learn.
- **Causes:** the one unit's rows listed all 10,961 reviews; every skill row asked for the current skill and `LessonData::order` hashed all 11,353 atoms to check its cache; `atom_named` lowercased every title per lookup and the map, built again each zoom frame, made millions; the map's labels were shaped again at every zoom step.
- **Now:** a deck's cards are one row a skill (or a deck with no skill) in a unit, as on the map ("N cards", how they stand, a click opens the Cards tab filtered to them); the current skill is worked out once a unit; the order's cache is checked by the sequence's hash and the atoms' count and lengths; titles are indexed; the pane keeps the built map until a scan; labels are sized in quarter points. Pointer moves 11 ms (p95), wheel turns 7.6 ms, the page 83 ms, Units 39 ms, a map zoom 17 ms.
- **The check:** the Learn check writes a course of the same size and shape in made-up words (`checks/learn/big_course.rs`) and holds it to frame budgets (`perf::Budget`: under 30 ms a hover or wheel turn, 25 ms a map zoom, 150 ms a tab, no frame building a view while idle); the code before failed the hover, wheel, tab and map-zoom budgets (243, 243, 1,181 and 33 ms on the generated course; `NOTOLIBRA_LEARN_PERF=generate` with the binary from before the fixes). The Learn check: 357 pass, 0 fail (twice). `cargo test -p learn`: 181 pass (new: titles found through the index, trimmed and in any case, and the order following an added atom and a changed sequence).
- **Left:** a hover in the course page still builds the whole Learn view: 392 skill rows in one unit (until assignments close units) cost about 8 ms to build and lay out. Virtualized lists, or rows in views of their own, would bring it to a small lesson's 4–5 ms. (Done in the development build's fix, next.)

<a id="course-lag-dev"></a>**The same lag in the development build, later that day** (Macklin: Learn's lesson pages "so laggy it is unusable", only on that tab, with the course in the vault, even on other lessons' pages). The numbers above were measured in a release build; the daily app is a development build (native/README.md), where the same copy of the course still took 340 ms a frame: a pointer move over the course page 339–416 ms (p95), a wheel turn 342–345 ms, the page 400–532 ms to show, Home 347 ms, a map zoom 81 ms and its settling 2.6 s. The release build had hidden a cost it pays in 8–11 ms a hover.
- **Causes:** checking which tests cover an atom (`LessonData::tests_of`, asked of all 11,346 atoms by every queue) compared every name of every test lowercasing both: the course's placement names 28 skills, so a queue made about 635,000 lowercased copies, some 65 ms in the development build. The course page worked the queue out five times a render, the lesson list (shown on every page when the pane is wide) twice more, and the map's bar once each frame it moved; every hover, wheel turn and scrollbar fade renders the page again. Then each wheel turn notified the Learn view (a scrolling element notifies the view it is in) and built the unit's 800-odd rows again.
- **Now:** tests are indexed by the atoms they name and names compare a character at a time (a queue: about 1 ms); the pane keeps the queue, next steps, units, progress and memory counts until something changes (a notify other than the page's scroll, a scan, the day's reviews, the minute); long lists' rows are views of 32 rows, and the page's scrollbar a view of its own, so a hover or a wheel turn builds only what changed. Development build, same copy, two runs: a pointer move 8.1–8.3 ms (p95), a wheel turn 4.3–4.4 ms (p50; 13.6–14.1 p95), the page 65–66 ms, Home 13–14 ms, a map zoom 6.8–6.9 ms and settling 0.56–0.58 s; with the lesson list open a hover is 5–6 ms on the course page and 2–4 ms on another lesson's; a small lesson's page is as before (hover 3.8–3.9 ms p95, a wheel turn 2.0–2.1 ms). Building `learn` or the Chat applet optimized (opt-level 3) measured no faster, so neither is.
- **The check:** `perf::check`'s budgets are now the development build's (`perf::Budget`: 16 ms a hover, a wheel turn (p95) and a map zoom (p50), 100 ms a tab, 150 ms the page or the map shown), it opens the lesson list over this lesson's page and another's, and the generated course has a placement over 28 skills like TOBIRA's, without which it missed the cost: the code from before fails it (a hover 229 ms, a wheel turn 229 ms, Home 231 ms, a map zoom 55 ms in the development build).
- **Left:** the first wheel turn over a pane builds the workspace again (13–19 ms; not Learn's), a zoom to a new label size shapes the labels once, and showing Home, Units or Skills builds all of the unit's rows (40–70 ms).

<a id="taught-when-set-aside"></a>**A skill set aside as known teaches its pages, November 5, 2026** (Macklin: "can you fix this in how the app works"). After the TOBIRA placement the tutor set "Follow the conversations and words of Beginning Lesson 1", 2 and 3 aside as known (`record_decision`'s `retire_atom` with `as: known`, which writes `skipped`). Their content items (pp. 31–37, 53–59, 85–95) were never going to be marked done, so the 270 or so words taught on those pages stayed untaught for good, in the area the placement showed weakest.
- **Now** (`learn::taught`, `item_done`): a content item counts as done for cards' places when it is marked done or its skill has `skipped` (by "I already know this" or `retire_atom` as known), both for the items whose ranges cover a place and for the fallback, any item done past a place none covers. A stage that starts `after:` a place goes by the same rule. A skill dropped from the plan (`retire_atom` as dropped) has no note left, so it teaches nothing. Undoing the decision brings the note back without `skipped`, and the next scan leaves its cards untaught again. A skill measured again after its skip (direct evidence newer than it) keeps its cards taught: the pages were already behind the learner.
- **Not changed:** the marks themselves (`Atom::content_marked`): study progress, the next content item, practices after an item, the skill a place belongs to on the map and the queue still go by what was marked done.
- **When it shows:** the tool's write and Undo rescan the lesson, which works out the taught cards; "I already know this" works them out at once. No restart.
- **Checked:** `cards::tests::a_skill_set_aside_as_known_teaches_its_pages` (skipped teaches its pages and one past them, unmarked and dropped don't); the hidden check's Japanese section retires one skill as known and one as dropped through the fake Claude, then undoes it (3 new checks). `cargo test -p learn` 184 pass; `NOTOLIBRA_LEARN_TEST=1` 360 pass, 0 fail.

<a id="card-audio-built"></a>**Card audio, November 5, 2026** (Macklin: "make sure the app supports audio in flashcards, if not make it something with first class support"). Before, the docs promised a card's audio on its first look, but the first look drew Markdown with no media, so `![[…mp3]]` showed as text, and no deck could list audio on a review. Now [Card audio](#card-audio) above: the `audio` field, players on the first look, reviews and the Cards tab, autoplay as a setting, R to replay, embeds played, `write_deck`'s check and report, the Japanese pack's guide (`audio` on recognition's back; a listening review optional; `pitch-listen` unchanged), and the deck builder's and tutor's prompts.
- **On Macklin's course:** a copy of `Learning/Japanese with TOBIRA` with `audio: "[[Audio/Beginning 1 vocabulary/<heading>.mp3]]"` on each of Beginning 1 vocabulary's 84 cards and `audio` on recognition's back: `lesson_tool check` found all 84 clips from the lesson-relative path, and reported the one renamed to a missing file. The vault's decks have no `audio` lines yet: adding them is a `write_deck` call per deck (or the deck builder mapping an audio column).
- **Tests:** `cargo test -p learn` 190 (new: the clip's forms, embeds found and split out, a deck's sides and first look with audio, autoplay and replay, resolution and missing clips, the setting). The Learn check's audio section (`check_audio.rs`, 13; alone with `NOTOLIBRA_LEARN_ONLY=audio`): TOBIRA's real 私.mp3 when Macklin's vault has it (else a generated WAV), the first look's two players and its autoplay, R, a real click on an embed's player, recognition silent on its front and playing with the answer, a listening review playing its front once, autoplay off and Reset; pictures `audio-first-look`, `audio-back`. The Japanese section gains `write_deck`'s refusal of an Ogg clip and its report of a missing one.

## Open questions

- Who sets `taught_in`: the tutor when it imports a deck against the learner's materials (the default), or the learner marking where each list starts.
- The stages: production and pitch at 3 days of recognition stability, stroke after production. Automatic, or switched on per course.
- The leech threshold (8 lapses) and the map's limits (40 cards a deck, opened from zoom 1.2).
- The default limits across lessons (30 new, 300 reviews a day) for a language with several reviews per card; they are now only defaults ([Limits are settings](#limits-are-settings-the-defaults-a-guide)).
- Whether a shared card's schedule should move to a vault-level deck once more than one lesson uses it.
- Asking Kurosio whether TOBIRA lesson mappings may ship in the pack.
- The sense stages: a new sense joining recognition at 3 days' stability, and whether an all-senses match ever stands (a word whose taught gloss really covers the entry).
- animCJK's Arphic terms: the kanji strokes can ship as data, with the licence text, a note of the change and the derived strokes freely available (November 5, 2026). Whether that suits the product, or KanjiVG (CC BY-SA 3.0) directly instead. (TUBELEX is BSD-3-Clause.)
- The linker's rule that a gloss matching every sense of a many-sense entry is uncertain, never sure (61 rows across the TOBIRA lists, such as お客さん "guest; customer"); and whether the deck builder should join a gloss-less list (Intermediate Kanji Words) to the vocabulary list's glosses before linking.

## Build order

1. Decks, schedule notes, the monthly log and the cache; `flip`, `type`, `cloze`; the migration of today's memory atoms, with `write_deck` replacing memories in `write_atoms`.
2. `taught_in`, the first look, stages and senses; limits and stages as settings (Learn's and the course page's settings, `set_limits`); the Cards tab; the map's aggregated moons; `lesson_status`'s memory summary.
3. Lists in the pipeline: lists as sources and a course's spine, the `deck-builder` role, `inspect_list` and `import_deck` (with `dry_run`), and the gate's report. Tested on a course with no pack first.
4. The Japanese pack: the pack builder and its data, lookup and the linker, renderers, the guide, `reading`, `pitch`, `stroke`, `pitch-listen`; `lookup_word`.
5. Macklin's Japanese course, made by the tutor from his vault's study lists ([Macklin's TOBIRA lists](#macklins-tobira-lists)) and his TOBIRA PDFs.
