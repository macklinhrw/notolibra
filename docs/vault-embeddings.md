# Search by meaning (vault embeddings)

November 3, 2026. Macklin asked to improve vault search, then for a test set and "the local embedding idea: the vault will keep embeddings stored which auto update with the vault incrementally", using "something like the new gemini embeddings model, but also test against the similar sized qwen3 embedding model". This records what was built, how it was measured, and what is open.

## The test set

`scripts/search/queries.json`: 48 queries over Macklin's own vault (kept out of the public repository, as it names personal notes), each with the notes that should come back, graded 2 (the answer) or 1 (also good). The answers were checked against the notes' text, and the queries were written the way they'd be typed, not lifted from the notes:

| Kind | Queries | Example |
| --- | --- | --- |
| known: a remembered title | 8 | "chore rotation" |
| typo: a misspelt or reworded title | 6 | "getting thigns done", "dijkstras algorithm" |
| topic: a few keywords | 8 | "causal self attention mask" |
| question: in words the note doesn't use | 24 | "fermented milk drink I make at home" (kefir.md) |
| cross: another language | 2 | "中国方言" |

The set leans on questions on purpose: that is where the app's search failed. It names Macklin's notes, so it only means something against that vault.

`scripts/search/eval.py` scores methods over notes at 10 results: MRR (1/rank of the first relevant note), nDCG (graded), hit@1, and found@10 (a best answer in the top 10). Its inputs:
- the app's current search, from `cargo run --release -p note_model --example search_eval` (`QUERIES=<file>` prints JSON: the palette's order, and its pages with their match scores and its blocks' notes);
- embedding rankings from `cargo run --release -p vault_embed --example eval -- <vault> <queries> <gemma|qwen> <model.gguf> <store>`, which embeds the vault with the app's own code (vault index, passages, store, model) and prints each query's nearest notes;
- `--show` marks each query's top 10 per method.

## Results

| Method | MRR | nDCG@10 | hit@1 | found@10 | known | typo | topic | question | cross |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Current search | 0.294 | 0.284 | 0.27 | 0.33 | 1.00 | 0.42 | 0.33 | 0.04 | 0.00 |
| EmbeddingGemma 2, 768 dimensions | 0.679 | 0.711 | 0.54 | 0.92 | 0.81 | 0.42 | 0.73 | 0.65 | 1.00 |
| EmbeddingGemma 2, 512 (shipped) | 0.694 | 0.716 | 0.54 | 0.90 | 0.88 | 0.45 | 0.77 | 0.64 | 1.00 |
| Qwen3-Embedding-0.6B, 1024 | 0.662 | 0.711 | 0.54 | 0.94 | 0.84 | 0.67 | 0.72 | 0.59 | 0.58 |
| Palette layout: Pages, then By meaning (shipped) | 0.666 | 0.703 | 0.52 | 0.92 | 1.00 | 0.50 | 0.55 | 0.61 | 1.00 |
| Palette layout: one fused list | 0.660 | 0.704 | 0.50 | 0.92 | 0.94 | 0.51 | 0.57 | 0.61 | 1.00 |

Per-kind columns are MRR. The palette rows were scored with 768 dimensions.

- **Embeddings fix what the current search can't:** questions go from 0.04 to 0.65 and a best answer is in the top ten for 9 queries in 10 instead of 1 in 3. Remembered titles stay the current search's strength (1.00).
- **The palette keeps both:** its Pages group (name matches) first, then a By meaning group of the notes nearest in meaning that Pages doesn't already show. That keeps every remembered title first (1.00) and finds 92% of answers in the top ten. Fusing the two into one list (exact and prefix title matches first, then reciprocal rank fusion of the rest) was no better and let a remembered title slip.
- **512 dimensions:** EmbeddingGemma 2 is trained so its vectors can be cut (Matryoshka). Cut and renormalized, 512 ranked as well as 768 (0.694 against 0.679, within the noise of 48 queries), 256 a little worse (0.666, found 0.88), 128 clearly worse (0.621). 512 keeps two thirds of the storage and scoring (`embed::Model::dims`).
- **EmbeddingGemma 2 against Qwen3-Embedding-0.6B:** close. EmbeddingGemma ranks a little better overall (MRR 0.694 against 0.662) and on questions, topics and the other language; Qwen is better on typos (0.67 against 0.45) and finds a best answer in the top ten slightly more often (0.94 against 0.90). With 48 queries those gaps are within noise. EmbeddingGemma costs less: 270M text parameters against 600M, 13 against 23 minutes to embed the vault, 12 against 21 ms a query, 1.5 against 2.3 GB in the evaluation process, and 512-number vectors (44 MB for the vault) against 1,024 (87 MB). It is the model the app uses; Qwen stays supported (`embed::Model::Qwen3Embedding06B`) for later comparisons.
- **Typos stay weak** with EmbeddingGemma (0.45): an embedding of "getting thigns done" isn't near the book's note. That is the lexical search's job (the plan's step 2: typo-tolerant word matching).

## Round two: pushing the scores (November 3, 2026)

Macklin: "lets keep trying to push improve the scores". To keep from tuning to the 48 queries, a separate agent that never saw any results wrote a held-out set first, `scripts/search/queries-holdout.json` (52 queries: 10 known, 8 typo, 10 topic, 19 question, 5 cross). Choices were made on the dev set (queries.json) and kept only if the held-out set agreed. Experiments run offline in `scripts/search/lab.py`, which reads a store's vectors, embeds queries through a llama-server running the same model (cached), and scores named variants on both sets; winners were then ported to the app's code and measured again with it.

| MRR (dev / held-out) | Before | After |
| --- | --- | --- |
| Current search, words only | 0.294 / 0.356 | 0.317 / 0.356 |
| Search by meaning | 0.694 / 0.862 | **0.773 / 0.901** |
| The palette (Pages, then By meaning) | 0.666 / 0.862 | **0.811 / 0.901** |

The "after" rows are the app's code (`vault_embed`'s eval example and `note_model`'s search). Found in the top ten: 94% on both sets.

What helped:
- **Hubness correction** (CSLS, Conneau et al. 2018). Stub notes with generic titles ("algorithm", "question", "tasks" in `80-89 Notes/89 Archive`) were near every query. Each passage's hubness, its mean cosine to its 10 nearest of up to 1,000 of the vault's note titles asked as queries ("probes"), times 0.3, is taken from its score. Meaning 0.692 → 0.750 dev, 0.862 → 0.885 held-out; held-out stayed at 0.881–0.888 for every neighbour count (5–50) and weight (0.2–0.4) tried, so it isn't tuned to the dev set.
- **A length term:** a note scores its best passage, so a lecture transcript of 300 passages had more chances at a close one than the focused note on the same idea. Subtracting 0.01 × ln(passages) took meaning to 0.768 dev, 0.918 held-out (0.01 was also the best weight on the dev set alone; larger weights helped held-out but hurt dev).
- **The search by words:** its fuzzy title matching matched letters scattered over long titles, so junk filled the palette's Pages group ahead of By meaning; it now needs the letters within twice the term's length plus two. A new tier matches titles through typos: every term a word of the title within one edit (4–7 letters) or two (8 and up, adjacent swaps counting as one), apostrophes ignored, so "getting thigns done", "dijkstras" and "blooms taxonomy" find their notes. Typo MRR 0.42 → 0.58 (dev); the palette rose from 0.666 to 0.759 with this alone. Searches stay 3–4.5 ms on the vault (each name's words are prepared when indexed, each query's terms once per search).

What didn't, and was left out:
- **Rerankers** (Qwen3-Reranker-0.6B, bge-reranker-v2-m3, reranking the top 30 notes' best passages, alone or fused with the embedding order): worse on both sets, and 0.3–1 s a query.
- **A title passage per note** (its folders and aliases under its title): no gain held-out.
- **Question-answering query prompt**, **blending notes whose text holds the words into By meaning**, **counting a note's second-best passage**, **ordering title matches by meaning**, **fewer Pages rows without exact or prefix matches**: no gain or worse.
- **Smaller passages** (600 bytes): a tie (palette 0.793 / 0.920) for 46% more storage.
- **Qwen3-Embedding-0.6B with the same corrections:** 0.682 / 0.840, still behind EmbeddingGemma 2.

What's left is mostly beyond these corrections: questions whose answer is a short note while long sources on the same subject rank near it (several are reasonable answers the grading counts as misses), and a few abstract questions the model doesn't connect ("how fast know-how about particular AI models becomes outdated" for "Tool-churn half-life").

## How it works

- **`native/crates/embed`:** the model runtime. llama.cpp (v0.8.0, `8642541b`, MIT) prebuilt as static libraries with Metal and its shaders embedded, vendored in `native/vendor/llama-cpp` by `native/scripts/build-llama-cpp.sh` (as Ghostty's terminal library is), so building the app needs no CMake. `src/shim.c` is the only code that sees llama.h: load a model, make contexts on it, tokenize, embed packed batches. Rust mirrors none of llama.cpp's structs, which change between releases (`llama-cpp-2`, the Rust binding crate, pins a llama.cpp too old for EmbeddingGemma 2's architecture). `Model` holds each model's prompts from its card:
  - EmbeddingGemma 2: queries `task: search result | query: …`, passages `title: <note title> | text: …`, mean pooling, 768 dimensions cut to 512.
  - Qwen3-Embedding-0.6B: queries `Instruct: Given a search query, retrieve relevant passages from the user's personal notes\nQuery:…`, passages `<title>\n…`, last-token pooling, 1024 dimensions.
  - Texts are cut to 1,024 tokens, keeping the last token (last-token pooling reads it). The GGUF Q8_0 of EmbeddingGemma 2 matches the reference sentence-transformers model at cosine 0.9999.
- **`native/crates/vault_embed`:** the vault's embeddings.
  - **Passages** (`passages.rs`): blocks separated by blank lines (fenced code kept whole) gathered to about 1,200 bytes, longer blocks cut at line ends, a heading starting a new passage; each passage starts with its heading path ("Trip › Food") and keeps its byte range in the note. Properties are left out. Macklin's vault: 6,569 notes, 42,704 passages.
  - **Store** (`store.rs`): `<vault>/.second-brain/embeddings/<model>.sqlite`, in the vault so it travels with it. Vectors are keyed by a hash of the exact text embedded (title included), as f16; notes list their passages' hashes and ranges with the index's revision of the note. A store made with another model, size, passage version or table layout is emptied; an unreadable one is moved aside and started again. It is derived: deleting it costs only time. Macklin's vault: 62 MB at 512 dimensions.
  - **Scoring:** a passage scores its cosine with the query less 0.3 times its hubness; a note scores its best passage less 0.01 × ln(its passage count) (round two, above). The probes are made once per store (up to 1,000 note titles, chosen by a hash of their paths) and kept in its `probes` table; hubness is computed in memory when the store is read (about a second for the vault, on a few threads) and for each passage as it is embedded.
- **Service** (`lib.rs`, `VaultEmbeddings`): follows the vault index. On start it loads the store into memory, then queues every note the store lacks or has at another revision, newest first; afterwards each index change queues the notes it changed (ahead of the backlog) and drops removed ones. A changed note is cut again and only passages never embedded before are embedded. Vectors no note uses are pruned after each full catch-up. One thread embeds, in batches of up to 2,048 tokens, resting as long as each batch took and stopping between batches when asked. Queries have their own llama.cpp context on the same loaded model, so they don't wait for indexing, and score every passage in memory (best passage per note) on a few threads.
- **The app** (`crates/app/src/embeddings.rs`):
  - Settings → Search: "Search by meaning" (`searchByMeaning`, off by default) and the model row: Download (about 300 MB, into the support folder's `models/`, written as `.part` and checked for GGUF), then its progress: loading, notes embedded and to go, ready. The service starts and stops as the setting, the vault or the model's presence change (`appearance::apply`, vault switches).
  - ⌘K: a **By meaning** group after Pages (kind "Meaning", capped at 6 in All like Pages): each row is the note's title with its nearest passage, and opens at that passage. The meaning search runs apart from the others and joins the rows when it comes, so a busy model never delays the literal results. It is skipped for Match case, Whole words and Exact phrase.
  - `search_vault` (the chats' agents): a "Notes close in meaning" section with each note's nearest passage and its line, under the same conditions. The Search tools' note to agents says so, and that a question or description works as a query.
  - The **Search applet**: under All, up to 6 notes close in meaning (less the pages listed) between the pages and the blocks, each with its nearest passage, a sparkles icon and a Meaning badge; the summary counts them. Folder scope applies. Skipped for Pages, Blocks and the strict filters.
  - The chat's **`@` menu**: after the notes whose names match, up to 4 notes close in meaning ("Close in meaning · folder"), then the names matched give or take a typo. Queries of 3 characters or more; they join the menu when they come.
- **Where it isn't:** `[[` link completion (it inserts a name being typed; it has the typo tiers below), the `((` block picker, Linked mentions and related-note suggestions (their own ranking; `nearest()` could feed the last).

**Names through typos everywhere names are picked** (November 3, 2026): `[[` completion, the Properties link fields and the chat's `@` menu (`note_model::completion::rank_wiki_files`) take the palette's page tiers after their literal ones: every term a word of the name give or take a typo (one edit for 4–7 letters, two from 8), then every term's letters close together. The name's typo data is made once with the catalog. On Macklin's 49,458 files a keystroke takes 5–14 ms; one or two letters used to take 120–170 ms, from sorting tens of thousands of matches with the collator, which a stable sort over the already sorted catalog avoids.

## Performance (M3 Max, Macklin's vault)

- **First embedding:** 13 min for 42,704 passages at full speed with EmbeddingGemma 2 (about 55 passages a second; the newest notes are searchable first). The app rests between batches, so in the app it takes about twice as long, in the background. Qwen3-Embedding-0.6B took 23 min (about 31 passages a second).
- **Opening a vault already embedded:** the store is read and found current in about 0.6 s; nothing is embedded.
- **A query:** 12–14 ms median with the GPU otherwise idle (embedding the query, then scoring 42,704 passages); up to about 70 ms while another model ran on the GPU.
- **Batch size and memory:** on the Learning folder (758 notes, 10,742 passages), 4,096-token batches embedded at 71 passages a second with a peak of 962 MB for the whole process (index included); 2,048-token batches ran at the same speed with 827 MB and a quarter less CPU (llama.cpp builds a mask the square of the batch for each batch), and give queries shorter turns on the GPU, so the app uses 2,048. With the feature on, the app holds roughly 0.6–0.8 GB more (the model, its two contexts, the vectors).
- **Model load:** 0.6 s; the first load after a new build also compiles llama.cpp's Metal shaders (about 7 s), which macOS then caches. Always off the UI thread.

## Exiting

ggml keeps its Metal device in a static whose destructor asserts that no buffer is left; a process exiting with a model loaded aborted ("GGML_ASSERT([rsets->data count] == 0)"), which in the app would have been a crash report on every quit. The shim tracks every model and context and frees them in an `atexit` handler registered after the first load (so it runs before ggml's statics are destroyed); decodes hold a read lock, the handler takes the write lock, so it waits for a decode in flight, and later calls are refused.

## Checks

- `cargo test -p vault_embed` (passages, store), `cargo test -p notolibra-native lens_model` (the palette's groups, By meaning less the pages listed).
- `NOTOLIBRA_TOOLS_TEST=meaning NOTOLIBRA_MODELS_DIR=<folder with the GGUF>` with the tools check's capture: search by meaning starts with its setting, the scratch vault is embedded into its `.second-brain/embeddings`, the palette lists Kefir.md by meaning for "fermented milk drink", a note written during the run is found by meaning, the Search applet lists it under All with a Meaning badge (`search-meaning.png`), and `search_vault` reports notes close in meaning (`lens-meaning.png`). `cargo test -p note_model --test wiki_completion` covers the typo tiers of `[[` and `@` (`WIKI_FILES=<paths> … -- --ignored` times them on a catalog).

## Open

- **The search by words' blocks** are still ordered by note title, and one note can fill them; By meaning and Pages come first in the palette, so it matters less there.
- **Weak matches:** By meaning always lists the 30 nearest notes, so after the real answers come unrelated ones (in the check's small vault, Kefir first and then daily notes). A cut-off relative to the best score would trim them; it needs tuning on the test set's score distribution.
- **Unsaved drafts** are searched by meaning only once saved.
- **Other devices:** the store lives in the vault; a synced vault would carry it (it is derived, so a conflict only costs re-embedding).
