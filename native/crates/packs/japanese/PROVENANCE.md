# Japanese pack: provenance

The pack is one file, `<support>/packs/japanese/japanese.pack` (`pack_japanese::default_path()`; the support folder is `NOTOLIBRA_SUPPORT_DIR`, else `~/Library/Application Support/Notolibra Native Prototype`). It is built from the files below and records each one's version and SHA-256 in its `meta` section (`Pack::meta()`), so a pack can always be traced to its inputs. Nothing at build time or run time reads remlang, Node or anything outside the files passed to the builder.

## Built November 5, 2026

```sh
cd native
CARGO_TARGET_DIR=target/packs CARGO_BUILD_JOBS=4 cargo run --release -p pack_japanese --example build_pack -- \
  ~/Programming/remlang/assets/resources \
  --kana-svgs <animCJK checkout>/svgsJaKana --kana-version 1c8c8ef45aa9dfe1e1129cb5462ddf59a50a65ce
```

48.3 MB, built in 8.3 s on the M3 Max (1.4 GB peak memory). Sources (remlang's `assets/resources`, except the kana, which remlang doesn't have):

| Source | File | Version | SHA-256 |
|---|---|---|---|
| JMdict (English, with examples), via jmdict-simplified | `jmdict-examples-eng-3.6.2.json` | jmdict-simplified 3.6.2, dictDate 2026-03-23 | `673d8b78cd4418b83ddeeb3404a463f3eb5dc04f52d32612ac9328fb19bbb601` |
| KANJIDIC2 (English), via jmdict-simplified | `kanjidic2-en-3.6.2.json` | 3.6.2, database 2026-82, 2026-03-23 | `5afd62f8cc5daaadb073c4878c7ed596cd9238e64e0cda91c2b45ad2700aa4c8` |
| KRADFILE, via jmdict-simplified | `kradfile-3.6.2.json` | 3.6.2 | `90369021899d89159ee6e079bccd7d83915daa3191f0c6ed7efc2473e088c086` |
| UniDic CWJ (accents only) | `unidic-cwj-3.1.1/lex_3_1.csv` | 3.1.1 | `887bc6dc865d7b839193d03bda50c50f1a36926cb84b567c39ac758da0b8d87d` |
| Kanjium | `kanjium/accents.txt` | master, fetched April 11, 2026 (revision not recorded by remlang) | `8bd0dd127dab32ceec94cb03ab1ba6b68858ea73421dfa1731af2f373deb4f20` |
| TUBELEX | `tubelex/tubelex-ja-310.tsv` | tubelex-ja-310 | `b5df41a0616d33e7764a9b22aba69b3934ab71f106be9ce82501894bee8199e7` |
| animCJK `svgsJa` (5,753 SVGs) | `animCJK/svgsJa` | changelog 2026-03-09 | `805d8557811781eb5424975c0a3064e2f8efe095649087e1f21330a29db4e465` (of the folder's `name\tsha256` lines) |
| animCJK `svgsJaKana` (177 SVGs) | `svgsJaKana` | commit `1c8c8ef4` (November 2, 2026) | `54d38e9173265e25479ae2013cf686ac178637c2b7d8066c9dfb44c22a8f24a3` |

Not used: JMnedict (names), RADKFILE (KRADFILE's inverse), UniDic beyond its accent columns, TUBELEX beyond each word's rank, animCJK's CSS and its Chinese sets. remlang has no Japanese Tatoeba file; the pack's sentences are JMdict's own (Tatoeba sentences linked to senses). `build_pack --tatoeba <jpn-eng.tsv>` adds a Tatoeba pairs export to the by-word pool when one is downloaded.

What it holds: 215,859 entries (444,593 search keys), 91,046 with pitch accents, 75,996 with a frequency rank, 31,972 sense-linked examples (25,982 distinct sentences), 13,020 characters (10,383 from KANJIDIC2, 5,930 with strokes).

## The port of remlang's seed

From remlang's `scripts/seed/languages/ja/index.ts` and `pitchAccent.ts` (April 12, 2026 hardening; its tests are ported in `src/pitch.rs`):
- entries as jmdict-simplified writes them; the frequency rank is the best TUBELEX rank among an entry's forms (each also tried NFKC and lowercase, as TUBELEX's words are);
- pitch: UniDic rows matched to entries by form and reading, then checked for lemma, script and part of speech; Kanjium only for entries UniDic doesn't cover, unchecked; an entry's accents ordered UniDic first, then by the entry's own reading order, accent order and number (remlang's runtime primary choice);
- the audit (`examples/pitch_audit.rs`): the build's statistics and its buckets of an entry and reading with several accents; `--ojad` fetches OJAD for the shown rows and compares (remlang's `ojadPitchAudit.ts`).

Two fixes, on purpose:
- UniDic's CSV is read as CSV. A field with several accents is quoted (`"0,2"`); remlang's `split(",")` broke those rows (about 150,000 of 879,222) and lost their accents.
- Kanjium accents written with a part of speech (`(名)3`) keep their number, and a Kanjium row with no reading uses its form when the form is kana.

The merge: UniDic matched 407,768 rows (141,657 accents), refused 7,799 for their lemma and 5,828 for their part of speech; Kanjium added 43,278 accents for entries UniDic lacked. Audit: 13,736 buckets with more than one accent, 3,904 of them Kanjium's only, 142 suspicious (UniDic rows from two lemmas; remlang's baseline before its hardening was 2,192). 六 reads ろく with the drop after 2, the case that started remlang's hardening.

## Open and lookup

Measured with `examples/lookup.rs --bench` (release build, the file in the page cache): open 0.07–0.4 ms (the file is mapped; only the section table and the small `meta` are read); a lookup that decompresses its chunk 0.3 ms median, 1.4 ms at most; a repeated one 4 µs; a kanji with its strokes 0.35 ms. Records are JSON in zstd frames of 64 entries or 32 characters (ruzstd's fastest level); the indexes (sorted folded forms, ids, code points) are raw, searched in place.

## The linker against Macklin's TOBIRA lists

`examples/evaluate_links.rs`, November 5, 2026, on his vault's `Tobira Study Lists` (read only; nothing of them is kept) and remlang's `assets/decklists/tobira-1`, `tobira-2`:

| List | Rows | Sure | Uncertain | No match |
|---|---|---|---|---|
| Tobira Vocabulary | 1,481 | 1,248 (84%) | 154 | 79 |
| Tobira Intermediate Vocabulary | 741 | 600 (81%) | 93 | 48 |
| Tobira Kanji Words | 2,105 | 1,720 (82%) | 302 (123 with no gloss) | 83 |
| Tobira Intermediate Kanji Words (no glosses) | 442 | 159 (36%) | 261 | 22 |

No match is mostly phrases (お礼を言う, 興味がある), patterns (あのNoun) and set expressions; uncertain says why (`Reason`): a weak gloss match, a gloss that matched every sense, close candidates, a loose form or no gloss.

Against remlang's links, on its own 1,527 rows: where both link, the same entry 98.2%; where remlang named senses (not "all senses"), the same entry and senses 88.0%; of the linker's sure links, the same entry 99.4%. remlang's 121 "all senses" links are never sure here. Most other differences are a sense remlang added (下 "under; below": remlang 0 and 2, here 0) or a tie between near-identical senses.
