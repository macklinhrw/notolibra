# The Japanese pack's guide

Decks with `pack: japanese` link their cards to the pack's dictionary: JMdict for words (`lookup_word` returns entries as jmdict-simplified writes them, with `pitch` and `frequencyRank`), KANJIDIC2 and animCJK's strokes for kanji. Cards come from the dictionary, never from memory: look a word up before writing its card.

## A word's card

- **Heading:** the word as the course writes it (its kanji form; kana for a word written in kana).
- **`id`:** `jmdict-<id>` (`jmdict-1358280` for 食べる). `import_deck` and `resolve_links` set it; `write_deck` takes it from `lookup_word`. One card per entry across the vault: a second course references it.
- **`reading`:** in hiragana, katakana for a loanword (as JMdict writes it): `reading: たべる`.
- **`pitch`:** the mora after which the pitch falls, 0 for none (heiban): `pitch: 2` for たべる (た low, べ high, る low). Several accents: `pitch: 0, 2`, the commonest first. From `lookup_word`'s `pitch[].drop` for that reading.
- **Senses:** only the senses a lesson teaches, by JMdict's sense number from 0, in JMdict's wording (`senses:` with `{ sense: 0, taught_in: … }`). Never the whole entry: a word grows a sense at a time, as later lessons use it. A row that can't be narrowed is marked *Needs a sense*, never given every sense.
- **Examples:** `lookup_word` with `examples_for_sense` gives JMdict's sentences for one sense (Tatoeba's); put one in `### Examples`, the word in bold.
- **`audio`:** the word said, when the course has a recording of it: a clip in the vault, `audio: "[[Audio/Beginning 1 vocabulary/私.mp3]]"` (mp3, m4a, aac, wav, aiff or flac). A path from the lesson's folder, the vault's root, or a file name found anywhere in the vault; Anki's `[sound:私.mp3]` is read too. `write_deck` reports a clip it can't find. The card's first look plays it, and so does any review that lists `audio` on a side. Leave it out when there is no recording: never point it at another word's clip.

## A word's reviews

Declare them on the deck (`reviews:`), in this order, so the stages start them one at a time:

```yaml
reviews:
  - { name: recognition, front: [word], back: [reading, meaning, pitch, examples, audio] }
  - { name: reading, kind: reading, front: [word], back: [reading] }
  - { name: production, front: [meaning], back: [word, reading] }
  - { name: pitch, kind: pitch, front: [word], back: [pitch] }
  - { name: pitch-listen, kind: pitch-listen, front: [word], back: [pitch] }
```

- `reading`: the learner types the kana (romaji turns into kana as typed); the app grades it.
- `pitch`: the learner marks the mora where the pitch falls, or none; the app grades it.
- `pitch-listen`: the learner hears the reading with two or three accents and picks the right one.
- Leave `pitch` and `pitch-listen` out for a word with no `pitch`.
- `audio` on recognition's back: the word is heard when the answer shows (and on its first look). A card without a clip shows the back without it. For listening practice, a deck can add `{ name: listening, front: [audio], back: [word, reading, meaning] }`: the clip plays on the front, and only cards with a clip get the review. `pitch-listen` stays as it is: its choices are sung on each accent, so a recording (one accent) would give the answer away; its front never plays a clip.
- A word written only in kana has no `reading` review.

## A kanji's card

- **Heading:** the character; **`id`:** `kanji-<character>` (`kanji-食`); fields `meaning`, `on`, `kun`, `strokes` (its stroke count). With fields named `kanji`, `on` or `kun`, `import_deck` links a one-character row to KANJIDIC2 and fills them.
- **Reviews:** `{ name: recognition, front: [kanji], back: [meaning, on, kun] }`, `{ name: production, front: [meaning, kun], back: [kanji] }` and `{ name: stroke, kind: stroke, front: [meaning, kun], back: [kanji] }`: writing it, stroke by stroke, checked against its strokes' order and direction. `stroke` starts after `production` holds; a deck where writing is taught later says so in `stages:`.
- **Kanji lists feed `stroke`:** one kanji deck per unit, from the course's kanji list (its lesson and page give `taught_in`). A word's deck doesn't get a `stroke` review: its kanji have their own cards.

## Lists

`import_deck` with `pack: japanese`: the word column is `heading`; a reading column maps to `reading`; the English gloss is `list_gloss` (the linker matches senses by it; it is kept, not shown); a part of speech maps to `pos`; a column of clips (file names, paths, or Anki's `[sound:…]`) maps to `audio`. Sure links get the entry's id, reading, pitch and the senses the gloss names. For an uncertain row, choose with `resolve_links` from its candidates by the list's gloss and the lesson: the entry, and only the senses this row teaches.
