//! `lookup_word`'s answer: entries as jmdict-simplified writes them (`id`,
//! `kanji`, `kana`, `sense` with `partOfSpeech` and `gloss`), with `pitch`
//! and `frequencyRank` added and each entry's card id; on request, one
//! sense's example sentences and the word's kanji (KANJIDIC2's readings,
//! meanings and stroke count, without the stroke outlines).

use crate::{JapanesePack, card_id};
use serde_json::{Map, Value, json};

/// The keys `lookup_word` takes.
pub const KEYS: [&str; 5] = ["word", "id", "examples_for_sense", "kanji", "limit"];

/// Entries returned unless `limit` says.
const LIMIT: usize = 5;

/// The tool's answer for its arguments, as JSON text.
pub fn lookup_word(pack: &JapanesePack, args: &Value) -> Result<String, String> {
    if let Some(object) = args.as_object() {
        let unknown: Vec<&str> = object.keys().map(String::as_str).filter(|k| !KEYS.contains(k) && *k != "lesson").collect();
        if !unknown.is_empty() {
            return Err(format!(
                "lookup_word takes {}, not {} (docs/learn-language-courses.md, section 3).",
                KEYS.join(", "),
                unknown.join(", ")
            ));
        }
    }
    let word = args
        .get("word")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .ok_or("lookup_word needs `word`: a word in kanji, kana or romaji (\"食べる\", \"たべる\", \"taberu\").")?;
    let limit = args.get("limit").and_then(Value::as_u64).map_or(LIMIT, |n| (n as usize).clamp(1, pack_japanese::pack::MAX_RESULTS));
    let id = args.get("id").and_then(|v| v.as_str().map(str::to_owned).or_else(|| v.as_u64().map(|n| n.to_string())));
    let mut entries = match &id {
        Some(id) => pack
            .data
            .entry(id)
            .map(|mut e| {
                for s in &mut e.sense {
                    s.examples.clear();
                }
                vec![e]
            })
            .ok_or_else(|| format!("No JMdict entry {id}."))?,
        None => pack.data.lookup(word),
    };
    let total = entries.len();
    entries.truncate(limit);
    let words: Vec<Value> = entries
        .iter()
        .map(|e| {
            let mut v = serde_json::to_value(e).unwrap_or(Value::Null);
            if let Some(o) = v.as_object_mut() {
                o.insert("cardId".into(), json!(card_id(&e.id)));
            }
            v
        })
        .collect();
    let mut out = Map::new();
    out.insert("query".into(), json!(word));
    out.insert("words".into(), Value::Array(words));
    if total > entries.len() {
        out.insert("more".into(), json!(format!("{} more entries; raise `limit` to see them", total - entries.len())));
    }
    if entries.is_empty() {
        out.insert(
            "note".into(),
            json!("No entry has this form exactly (inflected forms aren't looked up: give the dictionary form, 食べる not 食べました)."),
        );
    }
    if let Some(sense) = args.get("examples_for_sense") {
        let sense = sense.as_u64().ok_or("`examples_for_sense` is a sense's number from 0 (its place in `sense`).")? as usize;
        let entry = entries.first().ok_or("No entry to give examples for.")?;
        if sense >= entry.sense.len() {
            return Err(format!("{} has senses 0 to {}, not {sense}.", card_id(&entry.id), entry.sense.len().saturating_sub(1)));
        }
        out.insert("examples".into(), json!({ "id": entry.id, "sense": sense, "sentences": pack.data.examples(&entry.id, sense) }));
    }
    let want_kanji = args.get("kanji").and_then(Value::as_bool).unwrap_or(false) || word.chars().count() == 1;
    if want_kanji {
        let characters: Vec<Value> = word
            .chars()
            .filter(|c| pack_japanese::kana::is_kanji(*c))
            .filter_map(|c| pack.data.kanji(c))
            .map(|mut k| {
                k.strokes.clear();
                serde_json::to_value(k).unwrap_or(Value::Null)
            })
            .collect();
        if !characters.is_empty() {
            out.insert("kanji".into(), Value::Array(characters));
        }
    }
    serde_json::to_string_pretty(&Value::Object(out)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::pack;

    #[test]
    fn entries_as_jmdict_simplified_with_pitch_examples_and_kanji() {
        let out: Value =
            serde_json::from_str(&lookup_word(pack(), &json!({ "word": "taberu", "examples_for_sense": 0, "kanji": true })).unwrap())
                .unwrap();
        let word = &out["words"][0];
        assert_eq!(word["id"], "1358280");
        assert_eq!(word["cardId"], "jmdict-1358280");
        assert_eq!(word["kana"][0]["text"], "たべる");
        assert_eq!(word["sense"][0]["gloss"][0]["text"], "to eat");
        assert_eq!(word["pitch"][0]["drop"], 2);
        assert!(word["frequencyRank"].is_number());
        assert_eq!(out["examples"]["sentences"][0]["japanese"], "朝ご飯を食べました。");
        // The query was romaji: no kanji in it, so none listed.
        assert!(out.get("kanji").is_none());
        let k: Value = serde_json::from_str(&lookup_word(pack(), &json!({ "word": "食べる", "kanji": true })).unwrap()).unwrap();
        assert_eq!(k["kanji"][0]["literal"], "食");
        assert_eq!(k["kanji"][0]["strokeCount"], 9);
        assert!(k["kanji"][0].get("strokes").is_none());
    }

    #[test]
    fn refusals_name_what_is_taken() {
        let e = lookup_word(pack(), &json!({ "word": "x", "senses": 1 })).unwrap_err();
        assert!(e.contains("word, id, examples_for_sense, kanji, limit"), "{e}");
        assert!(lookup_word(pack(), &json!({})).unwrap_err().contains("needs `word`"));
        let none: Value = serde_json::from_str(&lookup_word(pack(), &json!({ "word": "食べました" })).unwrap()).unwrap();
        assert!(none["note"].as_str().unwrap().contains("dictionary form"));
    }
}
