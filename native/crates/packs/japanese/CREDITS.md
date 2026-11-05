# Japanese pack: credits and terms

The pack's data is a separate file in the app's support folder, built from the sources below and never compiled into the app's code. Each source's terms were read from its own files and sites on November 5, 2026 (not legal advice). The About screen should carry the attributions marked **About**.

| Source | What it is | Licence | What the pack uses |
|---|---|---|---|
| JMdict, KANJIDIC2, KRADFILE | The EDRDG's dictionary, kanji dictionary and kanji components (copyright James William Breen and the Electronic Dictionary Research and Development Group), as converted to JSON by jmdict-simplified 3.6.2 (Alexander Shutov) | CC BY-SA 4.0, under the EDRDG licence | Entries (forms, readings, senses), sense-linked example sentences, kanji meanings, readings, counts, grade, JLPT, frequency, radical, components |
| Tatoeba (through JMdict's examples) | Example sentences and their English, from the Tatoeba project (the Tanaka corpus) | CC BY 2.0 FR | The sentences JMdict links to senses; any Tatoeba export given to the builder |
| UniDic CWJ 3.1.1 | The UniDic Consortium's morphological dictionary of contemporary written Japanese (NINJAL; Teruaki Oka) | BSD-3-Clause (offered under GPL, LGPL or BSD; the pack takes BSD) | Accent types (`aType`) with their forms, readings, lemmas and parts of speech, to merge into entries |
| Kanjium | Uros O.'s kanji and pitch-accent database | CC BY-SA 4.0 | `accents.txt`, accents for entries UniDic lacks |
| animCJK | FM&SH's stroke-order SVGs, derived from Arphic's PL KaitiM fonts and Make Me a Hanzi | kanji SVGs: Arphic Public License; kana SVGs: LGPL-3.0-or-later | Each stroke's outline and median, in order |
| TUBELEX | Adam Nohejl et al.'s YouTube subtitle corpus word frequencies (NAIST) | BSD-3-Clause (the repository's LICENSE, which covers its frequency lists; the Hugging Face models say the same) | Each word's rank in `tubelex-ja-310.tsv` |

What each asks:
- **EDRDG** (JMdict, KANJIDIC2, KRADFILE): **About**: acknowledge the files' use and source, with links to the licence and the project pages (https://www.edrdg.org/edrdg/licence.html, https://www.edrdg.org/wiki/index.php/JMdict-EDICT_Dictionary_Project, https://www.edrdg.org/wiki/index.php/KANJIDIC_Project), on a separate screen such as About. Commercial use is allowed and the software needn't be open source; the data and anything derived from it stays under CC BY-SA 4.0, and no one may claim copyright over it. A donation is suggested where the app earns money.
- **Tatoeba**: **About**: attribute Tatoeba (https://tatoeba.org) and the licence (CC BY 2.0 FR).
- **UniDic**: **About** and the licence text: the BSD notice (copyright 2011–2021 the UniDic Consortium, 2022 Teruaki Oka) reproduced in the documentation of a binary distribution.
- **Kanjium**: **About**: "The pitch accent notation, verb particle data, phonetics, homonyms and other additions or modifications to EDICT, KANJIDIC or KRADFILE were provided by Uros O. through his free database." The pitch data derived from it stays CC BY-SA 4.0.
- **animCJK**: **About**: credit animCJK (https://github.com/parsimonhi/animCJK), Arphic and Make Me a Hanzi. The Arphic Public License treats the strokes in the pack as a modified copy of the fonts: it must ship with the licence text (ARPHICPL.TXT) unaltered, carry a notice of how and when it was changed (here: SVGs reduced to each stroke's path and median, November 5, 2026, by `pack_japanese`'s builder), and be "freely available" to anyone under the same licence. The rest of the pack is a separate work aggregated with it, which the APL allows. The kana (LGPL-3.0) must ship with the licence and stay replaceable, which a separate data file is.
- **TUBELEX**: the BSD notice (copyright 2022–2024 Adam Nohejl) in the documentation. Its README gives the paper to cite (Nohejl et al., COLING 2025).

The share-alike sources (JMdict, KANJIDIC2, KRADFILE, Kanjium, Tatoeba, animCJK's strokes) bind the data, not the app: the pack file as a whole is offered under their terms, and the app reads it as data.
