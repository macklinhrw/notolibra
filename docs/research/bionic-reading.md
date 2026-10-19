# Bionic reading: definition, open-source rules, evidence, and a recommended variant

Researched October 11, 2026. Behavior and evidence research only; no implementation was imported. Read against the [product specification](../product-design.md). `src/epub/bionic.ts` implements the Recommendation below; at the time of writing it held a provisional `ceil(length/2)` rule.

Sources are the creator's pages, the source code of open-source implementations (read at the commits named below), and the papers' own abstracts or full text. Where a paper was paywalled (403) the abstract came from Crossref or Europe PMC, and that is noted. Code was read, and for `text-vide` also executed, not paraphrased from READMEs.

## 1. What Bionic Reading is, by its creator

- Bionic Reading(R) is a trademarked method by Renato Casutt, owned by BRCG Casutt GmbH (Chur, Switzerland). Its homepage calls it a "reading method" and sells it as an OpenType font feature, a font converter, and an API; it cites view counts and testimonials, not studies. [bionic-reading.com](https://bionic-reading.com/)
- The official FAQ says it lets the eyes "skip" over words, supports "all languages that have their origin in the Latin alphabet", and that the apps support English and German. On ADHD and dyslexia it only describes what a research approach would look like and reports no results; it cites no studies. [FAQ](https://bionic-reading.com/faq/)
- IP: the patent page lists French publication **FR1755215**, copyright "(including computer programs)", and trademarks in the US (5557651), EU (015969488), UK, CH, JP, CA, AU, NZ. It says the company is the "exclusive rights holder" and points to separate "BR IP Licensing" and "BR API Licensing" pages. The claim text of FR1755215 could not be retrieved, so its scope is unknown. [patent-trademark](https://bionic-reading.com/patent-trademark/)
- **The official fixation function is not published.** Neither the homepage, FAQ, nor patent page gives a word-length rule. The only definitions found are secondary: Laughing Squid (reporting the company's launch material) glosses **Fixation** as "defining expression of letter combinations", **Saccades** as "defining Fixation points", and **Opacity** as "the visibility of personal Fixation". [Laughing Squid](https://laughingsquid.com/bionic-reading/) Third-party API wrappers show `fixation` and `saccade` as the request parameters, with no confirmed opacity parameter; the one "API v1" doc found is a community Notion page that could not be loaded, so ranges are unverified. [docs.rs/bionic_reading_api 0.1.1](https://docs.rs/bionic_reading_api)
- Practical reading of the three terms, consistent with every open-source clone below: **fixation** = how much of each word is emphasised, **saccade** = how often a word gets emphasis (every Nth word), **opacity** = how strong/visible the emphasis is.
- The rule most papers test is "bold the first half of each word, rounded up for odd lengths". Parker et al. state it as the default rule they tested ([ScienceBlog summary of the paper](https://scienceblog.com/s-bionic-reading-bolds-the-first-half-of-each-word-on-the-promise-of-more-efficient-reading-and-a-registered-eye-tracking-study-of-90-skilled-adult-readers-found-the-bolding-moved-their-first/)); Beelders gives no rule; Snell's abstract says "first half of each word" ([VU repository](https://research.vu.nl/en/publications/no-bionic-reading-does-not-work/)). This is an approximation of the proprietary output, not the official function.

**Licensing flag.** Behavior is clearly the creator's trademarked and (in France at least) patented method. The product spec says the app is proprietary. Do not label the feature "Bionic Reading"; call it something descriptive (for example "Emphasize word beginnings"). Whether a different rule or rendering avoids the patent claims needs a lawyer reading FR1755215 and any family members; this note does not give legal advice.

## 2. Open-source implementations

### text-vide (Gumball12), MIT; [commit 1353987](https://github.com/Gumball12/text-vide/tree/1353987f2bf12fae8553a90ab424a9c417a2aaa1)

- Words: `/(\p{L}|\p{Nd})*\p{L}(\p{L}|\p{Nd})*/gu`, so a run of letters and digits containing at least one letter. Numbers alone are skipped; "h2o" is one word; apostrophes and hyphens split words ("don't" gives "don" and "t"; the README's own example is `'<b>t</b>ext-<b>v</b>ide'`). HTML tags and entities are skipped by default. [index.ts](https://github.com/Gumball12/text-vide/blob/1353987f2bf12fae8553a90ab424a9c417a2aaa1/packages/text-vide/src/index.ts), [README](https://github.com/Gumball12/text-vide/blob/1353987f2bf12fae8553a90ab424a9c417a2aaa1/README.md)
- Bold length: `wordLength - index of the first boundary >= wordLength`, from five boundary tables selected by `fixationPoint` (1 to 5, default 1, [getOptions.ts](https://github.com/Gumball12/text-vide/blob/1353987f2bf12fae8553a90ab424a9c417a2aaa1/packages/text-vide/src/getOptions.ts), [getFixationLength.ts](https://github.com/Gumball12/text-vide/blob/1353987f2bf12fae8553a90ab424a9c417a2aaa1/packages/text-vide/src/getFixationLength.ts)). I ran the tables; bold letters for word lengths 1 to 12:

| fixationPoint | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 (default) | 0 | 1 | 2 | 3 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 |
| 2 | 1 | 1 | 1 | 2 | 3 | 4 | 5 | 5 | 6 | 7 | 7 | 8 |
| 3 | 1 | 1 | 1 | 2 | 3 | 3 | 4 | 4 | 5 | 5 | 6 | 6 |
| 4 | 0 | 1 | 1 | 2 | 2 | 2 | 2 | 3 | 3 | 3 | 4 | 4 |
| 5 | 0 | 1 | 1 | 1 | 2 | 2 | 2 | 2 | 2 | 3 | 3 | 3 |

  Its default is therefore much heavier than "half": all but the last letter or two of a short word. Point 4 to 5 approach "about a quarter to a third" for long words. Wrapper is `<b>`; no dimming. No CJK-specific handling (the README advertises "all languages that separate words with spaces").

### JiffyReader (browser extension, GPL-3.0), [commit 4bcc71c](https://github.com/ansh/jiffyreader-public-archive/tree/4bcc71c2d14057526027b4dd5e2c9a3723b1d3e7)

- Words: `/\p{L}+/gu` (letters only; apostrophes, hyphens and digits split). [documentParser.ts](https://github.com/ansh/jiffyreader-public-archive/blob/4bcc71c2d14057526027b4dd5e2c9a3723b1d3e7/src/services/documentParser.ts)
- Bold length: `length > 3 ? round(length * 0.7) : length`. Defaults `BR_WORD_STEM_PERCENTAGE: 0.7`, so words of 3 letters or fewer are bolded **entirely**, and a 10-letter word has 7 bold letters. The bold stem is further split into up to 4 "fixation parts" whose strength grows with `fixationStrength` (default 2), to add graded emphasis; the remainder is wrapped in `br-edge`. [preferences.ts](https://github.com/ansh/jiffyreader-public-archive/blob/4bcc71c2d14057526027b4dd5e2c9a3723b1d3e7/src/services/preferences.ts)
- Rendering: default `saccadesStyle: 'bold-600'` (a weight of 600, not 700), `edgeOpacity: 70`, `fixationEdgeOpacity: 80`, so the non-emphasised tail is **dimmed to 70 to 80% opacity**; optional underline style and 4 hue overrides. `saccadesInterval: 0` (default) means every word; the stylesheet supports `nth-of-type` intervals 0 to 4. [contentStyle.scss](https://github.com/ansh/jiffyreader-public-archive/blob/4bcc71c2d14057526027b4dd5e2c9a3723b1d3e7/src/styles/contentStyle.scss)
- Skips style/script/svg/input/textarea, and LaTeX text nodes. No CJK logic.

### itorr/bionic-reading.user.js (MIT), [commit 9881803](https://github.com/itorr/bionic-reading.user.js/blob/9881803c722dde84f875df35160ee7e00bcf2400/bionic-reading.user.js)

- Words: `/[a-zA-Z][a-z]+/g`, ASCII Latin only, at least 2 letters, so non-Latin text (including CJK) is untouched, and "McDonald" or an all-caps acronym matches only partially.
- Bold length: `scale` 0.5; words under 5 letters use `floor(len * 0.5)`, 5 and over use `ceil(len * 0.5)`; words ending in "ing" bold `len - 3` (so "reading" bolds "read"); optional `maxBionicLength` cap. Two-letter words get 1, three-letter words get 1.
- Options: `skipWords` with `excludeWords: ['is','and','as','if','the','of','to','be','for','this']` (default off); `saccade` (0 = every word, N = every (N+1)th word); `opacity` applied to the bold span (default 1); skips h1/h2, b/strong, code/pre, katex, editable regions; optional skipping of links that are bare URLs. Wrapper `font-weight: bold`.

### Converters that process EPUB: `dobrosketchkun/bionic-reading-epub-converter` ([commit 0898e26](https://github.com/dobrosketchkun/bionic-reading-epub-converter/blob/0898e264617a4b20ffef0b82561ba3140b2bfe8e/brec_v2.py)) and `crisanlucid/primusread` ([commit 3cbd836](https://github.com/crisanlucid/primusread/blob/3cbd8369d0bf33ef20ef7235d399345ad3b6918f/src/util/bionicSplit.ts))

- brec_v2: `\b[\p{L}\p{M}]+\b`; length 1 is left alone; 2 to 3 letters bold 1; 4 and over bold `len // 2`. Includes combining marks in the word.
- primusread `bionicSplit`: length at most 1 gives 0; 2 to 3 gives 1; otherwise `floor(len/2)`.
- Both are `<b>`-only and give no CJK treatment.

### Pattern across implementations

Bold share runs from about 25% (text-vide point 5) to 70% (JiffyReader); the middle of the road is "half of the word, but 1 letter for 2 to 3-letter words". Nobody treats numbers specially other than not matching pure digits; hyphens and apostrophes always split the word; only itorr offers a function-word stoplist; only JiffyReader and itorr dim or lighten the unemphasised part (JiffyReader) or the emphasised part (itorr `opacity`). None publishes an evidence-based reason for its numbers; the tables are heuristics. No implementation handles CJK, Arabic, or Hebrew deliberately.

## 3. Evidence

Bottom line first: **no peer-reviewed study found a reading-speed or comprehension benefit for skilled adult readers; one pilot suggests a possible decoding benefit for learners with specific learning disorders; none supports ADHD claims.** Notes on each, newest first. Effect sizes are mostly not reported because the results are null.

| Study | Sample | Finding |
| --- | --- | --- |
| Parker, Wang, Lee, Joseph (2026), *Royal Society Open Science*, registered report, [doi:10.1098/rsos.250177](https://doi.org/10.1098/rsos.250177) (abstract via [Crossref](https://api.crossref.org/works/10.1098/rsos.250177); design details via the [ScienceBlog write-up](https://scienceblog.com/s-bionic-reading-bolds-the-first-half-of-each-word-on-the-promise-of-more-efficient-reading-and-a-registered-eye-tracking-study-of-90-skilled-adult-readers-found-the-bolding-moved-their-first/), not the paper) | 90 skilled adult readers analysed (93 tested), EyeLink 1000 Plus, 4- and 8-letter target words in single sentences, unbolded vs start-bolded vs middle-bolded | Bolding moved initial landing positions toward the word start for longer words, but no difference in skipping, word reading time, sentence reading time or comprehension (Bayes factors favouring no difference, below 1/3; comprehension near 95% everywhere). Readability rating (1 to 10): unbolded 7.48, start-bolded 6.76, middle-bolded 5.43. Preference: 43 unbolded, 31 start-bolded, 16 middle-bolded (secondary source) |
| Mozina, Kovacevic, Blaznik (2025), *SAGE Open*, [doi:10.1177/21582440251376158](https://doi.org/10.1177/21582440251376158) (abstract via Crossref) | Younger and older adults, Georgia and Verdana, screen vs paper | Bionic format made reading time **longer**; no advantage on paper; comprehension and memorisation inconsistent; authors call for more tests |
| Beelders (2025), *J. Eye Movement Research* 18(5):49, [doi:10.3390/jemr18050049](https://pmc.ncbi.nlm.nih.gov/articles/PMC12565662/) (full text) | 53 adults, within-subject, two Hemingway passages (1,141 and 1,476 words), Tobii at 600 Hz | 131.1 vs 130.8 wpm (t(52)=0.13, p=.9); fixation duration 232.9 vs 228.4 ms (p=.3); fixations per word p=.8; fixations spread through the word, not concentrated on the leading letters; comprehension quizzes given but not reported. Bold rule and weights not specified |
| Spear et al. (2025), *Attention, Perception, & Psychophysics*, [doi:10.3758/s13414-025-03067-w](https://doi.org/10.3758/s13414-025-03067-w) (abstract via [Europe PMC](https://www.ebi.ac.uk/europepmc/webservices/rest/search?query=DOI:10.3758/s13414-025-03067-w&resultType=core&format=json); N not retrieved) | Paragraph reading, five bolding conditions | Bolding the first half did not help versus bolding the middle or last half, and **cost** relative to unbolded text; seeing only the first few letters did not suffice to recognise words; not beneficial for any subgroup on speed or eye movements |
| Snell (2024), *Acta Psychologica* 247:104304, [doi:10.1016/j.actpsy.2024.104304](https://research.vu.nl/en/publications/no-bionic-reading-does-not-work/) (abstract only) | 32 adults (N per Beelders), 100 Dutch paragraphs | No reliable difference in reading time between Bionic and normal text |
| Readwise (2022), [blog post](https://blog.readwise.io/bionic-reading-results/) (not peer reviewed) | 1,916 retained of 3,334 starters, online, two ~1,000-word essays, Literata | 325.3 vs 327.9 wpm, 2.6 wpm slower with Bionic, p=.055; comprehension 88% in both; self-selected and uncontrolled |
| Vascelli et al. (2026), *J. Clinical and Developmental Psychology* 8(1), [doi:10.13129/2612-4033/0110-5056](https://riviste.unime.it/index.php/JCDP/article/view/5056) (abstract) | Pilot, 26 adolescents (20 with specific learning disorders, 6 neurotypical), no standardised reading measures | More correctly read letters per minute in the SLD group; error reduction not significant; neurotypical group no gain and slightly lower accuracy; authors stress severe limits |
| Paleshnikova (2024, thesis, EEG, ADHD readers), Ariyani (2023, N=30, no control), Egeberg (2023, thesis, 6th graders), Budomo et al. (2023) | | Second-hand, as summarised in Beelders: no benefit for ADHD readers; no comprehension gain in children; some motivation or self-efficacy gains. Not read directly |

Reading across: the same "shorter but more numerous fixations" pattern appears in two studies (Spear 2025 and Mozina 2025, as summarised in the ScienceBlog piece), which is a cost signal not a gain. The ADHD claim has no supporting peer-reviewed result found. The dyslexia/SLD claim rests on one small uncontrolled pilot and should not be repeated in the UI. I could not trace a source for the widely repeated "26% faster" claim and ignore it.

### Reading-science context (why a benefit was not expected)

- Skilled readers' first fixation on a word usually lands between the word beginning and its centre (the preferred viewing location), shifting with launch distance and word length; this is a landing tendency, not a requirement to see the beginning first. [Rayner 1979](https://doi.org/10.1068/p080021); [McConkie et al. 1988](https://doi.org/10.1016/0042-6989(88)90137-x). Bolding is a strong low-level cue that can move landing positions (Parker 2026), but eyes already land near the optimal place, so there is little to gain.
- Fixation durations and word skipping are driven mostly by word frequency, predictability and length; short, frequent words are often skipped without extra help. Perceptual span extends about 14 to 15 letters to the right of fixation with word-length information available farther out. [Rayner 1998 review](https://doi.org/10.1037/0033-2909.124.3.372); [Rayner, Well, Pollatsek, Bertera 1982](https://doi.org/10.3758/bf03204186); [Rayner & Pollatsek 1975](https://doi.org/10.1016/0010-0285(75)90005-5). I did not verify these specific numbers in the primary papers; the abstracts fetched only cover topics.
- Word-initial letters do carry disproportionate identity information and parafoveal preview of them speeds later recognition (same review), which is the plausible theoretical basis for the method. However Spear 2025 explicitly found that access to the first few letters was not enough to recognise whole words, and Snell's abstract notes theory can predict a **cost** (visual crowding from uneven letter weights, disrupted word-shape cues).
- So: a benefit is theoretically possible but not demonstrated; costs (slower reading, lower rated readability) are the more consistent finding.

## 4. Typographic variants

- **Weight contrast (bold prefix):** this is what every study tested. No study varied weights; Beelders did not state them. The nearest implementation reference is JiffyReader's default of **600** over 400 rather than 700. There is no empirical comparison of 600 vs 700, so any choice here is a design judgment.
- **Dimming the tail:** only JiffyReader ships it (tail at 70 to 80% opacity). No study tested it. It lowers contrast of the majority of the text, which interacts with the app's reader-contrast setting (`contrastMix` in `src/epub/preferences.ts`) and accessibility; I found no evidence it is less disruptive.
- **Both:** JiffyReader's default is both; no evidence either way.
- **Least disruptive:** evidence is only indirect. Parker 2026 rated start-bold 0.7 points below unbolded and middle-bold 2.0 below on a 10-point scale, so more uneven text was rated worse; one third of readers preferred start-bolded text over unbolded. That supports offering a milder emphasis and keeping it opt-in, not a claim that milder is proven better.
- Engineering note (not from a source): heavier weights change glyph widths, so the toggle repaginates a paginated reader; a smaller weight step and a family with a real intermediate weight reduce reflow and synthesized-bold artefacts.

## Recommendation

State of evidence: **strong** that bolding word beginnings does not improve reading speed or comprehension in skilled adults (5 independent null or negative eye-tracking and behavioural results, 2024 to 2026, including a 90-person registered report); **weak and unreplicated** for learners with specific learning disorders (one 26-person pilot); **none** for ADHD. The defensible reason to ship it is user preference and comfort: about a third of skilled readers in the largest preference sample chose it. Ship it as an opt-in appearance setting, default off, with no speed or focus claims in the UI or marketing.

**Name.** Not "Bionic Reading" (trademark, and patent FR1755215 of unknown scope). Suggested label: "Emphasize word beginnings".

**Tokens.** Split text into runs of `\p{L}\p{M}*` (letters plus combining marks, so accents are not cut). Count length in letters (grapheme clusters, using code points is enough for Latin, Cyrillic, Greek). Remove soft hyphen U+00AD from the word before measuring and join runs across it.

**Prefix-length function** `n = prefix(L)` where L is the run's letter count, with intensity levels. Never emphasise the whole word; `n <= L - 1`.

| Level | Rule | L=1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 12 | 14+ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Light | L<=3: 0; else `min(3, round(L / 4))`, min 1 | 0 | 0 | 0 | 1 | 1 | 2 | 2 | 2 | 2 | 3 | 3 | 3 |
| Medium (default when on) | L<=2: 0; L=3: 1; else `min(5, ceil(0.4 L))` | 0 | 0 | 1 | 2 | 2 | 3 | 3 | 4 | 4 | 4 | 5 | 5 |
| Strong | L=1: 0; else `ceil(L / 2)`, but `<= L-1` | 0 | 1 | 2 | 2 | 3 | 3 | 4 | 4 | 5 | 5 | 6 | 7 |

Rationale: Strong is the first-half-rounded-up rule the studies tested (and the app's provisional rule). Medium shrinks it to about 40% and caps long words at 5 letters, since the landing tendency is near the start and a long bold run gains nothing. Light is roughly text-vide's lightest tables. 1 to 2-letter words get no emphasis in Light and Medium because short frequent words are mostly skipped and the emphasis is mostly noise there; Strong only emphasises the first letter of 2-letter words and half of 3-letter words as the studied rule does.

**Skip entirely:** tokens containing digits (the run split already makes "3rd" into "rd"; treat any whitespace-delimited token containing a digit as a number and skip all its runs), URLs and email addresses (regex `https?://\S+|\S+@\S+`), words inside `code, pre, kbd, samp, tt, var, script, style, svg, math, rt, rp, textarea` (the current `skipped` set), and any text whose computed `font-weight` is already 600 or more (headings, `b`, `strong`, table headers), where extra bold is invisible or noisy. All-caps tokens of 2 to 5 letters (acronyms) get no emphasis. No function-word stoplist: length thresholds already handle most, and a stoplist is English-only.

**Hyphens and apostrophes.** Treat each run as its own word: hyphens (`-`, U+2010, U+2011, en dash) and apostrophes (`'` and U+2019) end a run, so "well-known" gives "well" and "known", "l'homme" gives "l" (no emphasis) and "homme", "don't" gives "don" (1 letter bold at Medium) and "t" (none), and "John's" gives "John" and "s". This matches text-vide and JiffyReader and keeps French and Italian elisions correct without special cases. Trailing and leading punctuation is naturally excluded because it is not part of a run. Because the reader operates per text node (`fixations(text)`), a word split by an inline element such as `<i>` mid-word is measured in pieces; accept that limitation.

**Scripts.** Apply only to runs whose letters are all Latin, Cyrillic, or Greek (check with `\p{Script=Latin}`, `\p{Script=Cyrillic}`, `\p{Script=Greek}`). Skip, with no emphasis: CJK, Thai, Lao, Khmer, Myanmar (no word spacing; no "word beginning" concept without a dictionary segmenter, and no evidence); Hangul; Arabic, Hebrew, Syriac and other right-to-left scripts (word beginnings are on the right, and Arabic cursive joining changes shape with a style change); and Indic scripts (conjuncts and combining signs make an arbitrary prefix cut grapheme clusters). Also skip when the element's language is one of these, even if embedded Latin appears. There is no evidence for any non-Latin script, so the setting should say "Latin, Cyrillic, Greek text only".

**Saccade (every Nth word).** Do not expose. No study tests it, the upstream implementations default it to off (itorr `saccade: 0`, JiffyReader `saccadesInterval: 0`), and it makes the texture more irregular, which is the direction the readability ratings penalised. Keep the code path trivially extensible but unshipped.

**Rendering.** Same font family; emphasised prefix `font-weight: 600` (Light 500 if the face has it), remainder unchanged at the book's normal weight (400 body text). Use a family or variable font with real intermediate weights; if the chosen reader font has only 400 and 700, fall back to 700 for Strong only and use Light/Medium with 600 variable only where the font provides it (otherwise snap to 700 and accept a heavier look). Do **not** dim the remainder by default: dimming lowers contrast of most of the text and has no support; if dimming is ever offered it should be a separate option applied through the existing contrast mix so contrast does not fall below 4.5:1. Leave letter-spacing alone. The existing `font-weight: bolder` in `bookStyles` becomes bolder-than-400 = 700 and should become the explicit values above.

**User-adjustable intensity.** Offer a single three-position control, Light / Medium / Strong, mapped to the prefix tables above (the closest analogue to Casutt's "fixation" and text-vide's `fixationPoint`), with Medium as the default once enabled, and the toggle off by default. Do not expose opacity or saccade. No speed claims anywhere: the honest framing is "changes how text looks; some readers find it easier to follow, studies show it does not make most readers faster".

**Caveats on this recommendation.** Medium and Light are design choices, not empirically optimised; no study varied bold fraction, weight, or dimming. The registered report's design details were taken from a secondary summary because the paper itself returned 403. Preference data (43/31/16) comes from that same summary. If the product wants stronger grounds, run a small in-app A/B on comfort (not speed) rather than rely on the literature.
