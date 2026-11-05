//! The pack's records, shaped as jmdict-simplified's JSON (`id`, `kanji`,
//! `kana`, `sense` with `partOfSpeech`, `gloss`, …) so a tool can return them
//! as agents know them, with `pitch` and `frequencyRank` added. Empty lists
//! and missing values are left out of the JSON.

use serde::{Deserialize, Serialize};

fn is_false(value: &bool) -> bool {
    !*value
}

/// A JMdict entry.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// JMdict's sequence number, as jmdict-simplified writes it ("1358280").
    pub id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kanji: Vec<KanjiForm>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kana: Vec<KanaForm>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sense: Vec<Sense>,
    /// Pitch accents: UniDic's where it has the entry, else Kanjium's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pitch: Vec<PitchAccent>,
    /// TUBELEX rank (1 is most frequent) of the entry's most frequent form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequency_rank: Option<u32>,
}

impl Entry {
    /// Some form is marked common (JMdict's news1, ichi1, spec1/2, gai1).
    pub fn is_common(&self) -> bool {
        self.kanji.iter().any(|k| k.common) || self.kana.iter().any(|k| k.common)
    }

    /// The first kanji form, else the first kana.
    pub fn headword(&self) -> &str {
        self.kanji
            .first()
            .map(|k| k.text.as_str())
            .or(self.kana.first().map(|k| k.text.as_str()))
            .unwrap_or("")
    }

    pub fn first_reading(&self) -> &str {
        self.kana.first().map(|k| k.text.as_str()).unwrap_or("")
    }

    /// The kana readings that apply to a kanji form.
    pub fn readings_of(&self, kanji: &str) -> Vec<&str> {
        self.kana
            .iter()
            .filter(|k| {
                k.applies_to_kanji.is_empty()
                    || k.applies_to_kanji.iter().any(|a| a == "*" || a == kanji)
            })
            .map(|k| k.text.as_str())
            .collect()
    }

    /// The entry's pitch accents for one reading (hiragana or katakana).
    pub fn pitch_for(&self, reading: &str) -> Vec<&PitchAccent> {
        let reading = crate::kana::katakana_to_hiragana(reading);
        self.pitch.iter().filter(|p| p.reading == reading).collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KanjiForm {
    #[serde(default, skip_serializing_if = "is_false")]
    pub common: bool,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KanaForm {
    #[serde(default, skip_serializing_if = "is_false")]
    pub common: bool,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Kanji forms this reading belongs to; `["*"]` (or empty) for all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub applies_to_kanji: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sense {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub part_of_speech: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub applies_to_kanji: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub applies_to_kana: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<Xref>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub antonym: Vec<Xref>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub field: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dialect: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub misc: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub info: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub language_source: Vec<LanguageSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gloss: Vec<Gloss>,
    /// JMdict's sense-linked examples (Tatoeba sentences), as
    /// jmdict-simplified's examples file has them. `Pack::lookup` leaves them
    /// out; `Pack::examples` returns them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<JmdictExample>,
}

impl Sense {
    /// The English glosses joined as dictionaries print them ("to eat; to live on").
    pub fn gloss_text(&self) -> String {
        self.gloss
            .iter()
            .map(|g| g.text.as_str())
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// A cross-reference: `[kanji, kana, sense]`, `[kanji or kana, sense]` or
/// `[kanji or kana]`, sense numbers from 1.
pub type Xref = Vec<XrefPart>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum XrefPart {
    Text(String),
    Sense(u32),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanguageSource {
    #[serde(default)]
    pub lang: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub full: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub wasei: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gloss {
    #[serde(default = "eng")]
    pub lang: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gender: Option<String>,
    /// "literal", "figurative", "explanation", "trademark".
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub text: String,
}

fn eng() -> String {
    "eng".into()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JmdictExample {
    #[serde(default)]
    pub source: ExampleSource,
    /// The form of the word as it appears in the sentence.
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub sentences: Vec<ExampleSentence>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExampleSource {
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExampleSentence {
    pub lang: String,
    pub text: String,
}

/// One pitch accent of one reading.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitchAccent {
    /// The reading, in hiragana, as the entry's `kana` writes it (folded).
    pub reading: String,
    /// The form the source gave the accent for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub form: String,
    /// The mora after which pitch drops; 0 for heiban (no drop).
    pub drop: u8,
    /// Morae in the pronunciation (UniDic's pronBase, else the reading).
    pub mora: u8,
    pub pattern: Option<crate::pitch::PitchPattern>,
    pub source: PitchSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PitchSource {
    Unidic,
    Kanjium,
}

/// A character: KANJIDIC2 data for a kanji, with animCJK's strokes and
/// KRADFILE's components; for a kana, its strokes only.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Character {
    pub literal: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meanings: Vec<String>,
    /// On'yomi, katakana as KANJIDIC2 writes them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on: Vec<String>,
    /// Kun'yomi, with KANJIDIC2's `.` before okurigana and `-` for affixes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kun: Vec<String>,
    /// Readings used in names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nanori: Vec<String>,
    /// KANJIDIC2's stroke count (its first; others are common miscounts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_count: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<u8>,
    /// Old JLPT level (4 easiest, 1 hardest), as KANJIDIC2 has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jlpt: Option<u8>,
    /// Newspaper frequency rank (1 to 2,500).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequency: Option<u16>,
    /// Classical (Kangxi) radical number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radical: Option<u8>,
    /// KRADFILE's components.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<String>,
    /// animCJK's strokes, in writing order, in a 1024 × 1024 box (y down).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strokes: Vec<Stroke>,
}

/// The box animCJK's strokes are drawn in (`viewBox="0 0 1024 1024"`).
pub const STROKE_BOX: u32 = 1024;

/// One stroke: its outline (SVG path `d`, more than one when animCJK splits
/// a stroke that crosses itself, as in あ) and its median, the line a brush
/// follows from start to end (animCJK's dashed animation path; its
/// direction is the stroke's).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stroke {
    pub outline: Vec<String>,
    pub median: Vec<[i32; 2]>,
}

/// An example sentence with its English.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Example {
    pub japanese: String,
    pub english: String,
    /// The word's form in the sentence, when the source marks it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub form: String,
    /// "jmdict" for JMdict's examples of that sense; "tatoeba-word" for a
    /// sentence found by the word, its sense not known.
    pub source: String,
    /// The Tatoeba sentence id, when known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_id: String,
}
