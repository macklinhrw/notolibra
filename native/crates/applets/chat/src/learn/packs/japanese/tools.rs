//! `lookup_word`, the Japanese pack's tool for the tutor and the deck
//! builder (docs/learn-language-courses.md, section 3): a word's entries as
//! jmdict-simplified's JSON, so cards come from the dictionary, not from a
//! model's memory. Offered only while the pack's data is installed
//! (`packs::offered`).

use crate::agent_tools::{Call, Category, Effect, Tool, ToolResult, boolean, integer, ready, string};
use gpui_kit::*;
use serde_json::json;

/// The pack's tools, by name.
pub const NAMES: [&str; 1] = ["lookup_word"];

fn lookup_word(call: Call, cx: &mut App) -> Task<ToolResult> {
    let Some(pack) = learn_japanese::installed() else {
        return ready(Err(format!("lookup_word needs the Japanese pack's data. {}", learn_japanese::install_hint())));
    };
    let args = call.args.value();
    crate::agent_tools::background(cx, move || learn_japanese::lookup::lookup_word(&pack, &args))
}

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "lookup_word",
        category: Category::Learn,
        effect: Effect::Reads,
        description: "Looks a Japanese word up in the Japanese pack's dictionary (JMdict, with KANJIDIC2 for kanji) and returns its entries as jmdict-simplified's JSON does: each word's `id`, `kanji` and `kana` forms (`common`, `appliesToKanji`), `sense` (with `partOfSpeech`, `gloss`, `misc`, `info`), plus `pitch` (each reading's accent: `drop`, the mora after which the pitch falls, 0 for none; `pattern`; its source, UniDic or Kanjium), `frequencyRank` (TUBELEX, 1 most frequent) and `cardId` (the id a card for it has: jmdict-<id>). `word` is the dictionary form in kanji, kana or romaji (食べる, たべる, taberu; inflected forms aren't found). `examples_for_sense` adds that sense's example sentences (JMdict's, from Tatoeba; else sentences containing the word, marked tatoeba-word); `kanji: true` adds KANJIDIC2's data for each kanji in the word (meanings, on and kun readings, stroke count, grade, JLPT, components). Use it for every card of a deck with `pack: japanese`, never your own memory of the word. docs/learn-language-courses.md, section 3.",
        schema: || {
            (
                json!({
                    "word": string("The word: kanji, kana or romaji, in its dictionary form (食べる, たべる, taberu)."),
                    "id": { "type": ["string", "integer"], "description": "A JMdict id (\"1358280\" or \"jmdict-1358280\") to return that entry only." },
                    "examples_for_sense": integer("A sense's number (from 0, its place in `sense`) of the first entry (or `id`'s): its example sentences.", 0),
                    "kanji": boolean("true: KANJIDIC2's data for each kanji in the word (always for a single character)."),
                    "limit": integer("Entries at most (default 5).", 1),
                    "lesson": string("The lesson (its note's path or title); not needed.")
                }),
                &["word"],
            )
        },
        title: |args, running| format!("{} {}", if running { "Looking up" } else { "Looked up" }, args.show("word")),
        run: lookup_word,
    }]
}
