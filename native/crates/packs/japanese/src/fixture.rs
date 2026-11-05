//! A tiny pack built from hand-made source snippets (JMdict-shaped entries,
//! a few UniDic and Kanjium lines, two animCJK-shaped SVGs), so the pack's
//! tests and the app's Learn check run without the 800 MB of real sources
//! or the 48 MB pack. The entries' ids are JMdict's; their senses are cut
//! down and their examples made up.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::builder::{Sources, build};

/// Entries in the fixture pack.
pub const ENTRIES: u32 = 19;

/// Writes the fixture's sources under `dir/resources` and builds
/// `dir/japanese.pack` from them; returns the pack's path.
pub fn build_fixture(dir: &Path) -> io::Result<PathBuf> {
    let resources = dir.join("resources");
    write_sources(&resources);
    let sources = Sources::from_resources(&resources)?;
    let out = dir.join("japanese.pack");
    build(&sources, &out, &mut |_| {})?;
    Ok(out)
}

fn jmdict() -> serde_json::Value {
    let sense = |pos: &[&str], glosses: &[&str]| serde_json::json!({ "partOfSpeech": pos, "appliesToKanji": ["*"], "appliesToKana": ["*"], "related": [], "antonym": [], "field": [], "dialect": [], "misc": [], "info": [], "languageSource": [], "gloss": glosses.iter().map(|g| serde_json::json!({ "lang": "eng", "gender": null, "type": null, "text": g })).collect::<Vec<_>>() });
    let kanji =
        |t: &str, common: bool| serde_json::json!({ "common": common, "text": t, "tags": [] });
    let kana = |t: &str, common: bool| serde_json::json!({ "common": common, "text": t, "tags": [], "appliesToKanji": ["*"] });
    let mut taberu_eat = sense(&["v1", "vt"], &["to eat"]);
    taberu_eat["examples"] = serde_json::json!([{ "source": { "type": "tatoeba", "value": "1001" }, "text": "食べ", "sentences": [{ "lang": "jpn", "text": "朝ご飯を食べました。" }, { "lang": "eng", "text": "I ate breakfast." }] }]);
    let mut suru_do = sense(&["vs-i"], &["to do", "to carry out", "to perform"]);
    suru_do["examples"] = serde_json::json!([{ "source": { "type": "tatoeba", "value": "1002" }, "text": "する", "sentences": [{ "lang": "jpn", "text": "宿題をする。" }, { "lang": "eng", "text": "I do my homework." }] }]);
    let mut suru = serde_json::json!({ "id": "1157170", "kanji": [kanji("為る", false)], "kana": [kana("する", true)], "sense": [suru_do, sense(&["vs-i"], &["to cause to become", "to make (into)"]), sense(&["vs-i"], &["to serve as", "to act as"]), sense(&["vs-i"], &["to wear (accessories)", "to put on (a tie)"])] });
    suru["sense"][0]["misc"] = serde_json::json!(["uk"]);
    serde_json::json!({
        "version": "3.6.2",
        "dictDate": "2026-03-23",
        "words": [
            { "id": "1358280", "kanji": [kanji("食べる", true)], "kana": [kana("たべる", true)], "sense": [taberu_eat, sense(&["v1", "vt"], &["to live on (e.g. a salary)", "to live off", "to subsist on"])] },
            suru,
            { "id": "1365580", "kanji": [kanji("箸", true)], "kana": [kana("はし", true)], "sense": [sense(&["n"], &["chopsticks"])] },
            { "id": "1489980", "kanji": [kanji("橋", true)], "kana": [kana("はし", true)], "sense": [sense(&["n"], &["bridge"])] },
            { "id": "1607950", "kanji": [kanji("酒", true)], "kana": [kana("さけ", true)], "sense": [sense(&["n"], &["alcohol", "sake"])] },
            { "id": "1270190", "kanji": [kanji("お酒", true)], "kana": [kana("おさけ", true)], "sense": [sense(&["n"], &["alcohol", "sake (rice wine)"])] },
            { "id": "1586910", "kanji": [kanji("挨拶", true)], "kana": [kana("あいさつ", true)], "sense": [sense(&["n", "vs", "vi"], &["greeting", "greetings"]), sense(&["n", "vs", "vi"], &["speech (congratulatory or appreciative)", "address"])] },
            { "id": "1078970", "kana": [kana("テレビ", true)], "sense": [sense(&["n"], &["television", "TV"])] },
            { "id": "1311110", "kanji": [kanji("私", true)], "kana": [kana("わたし", true)], "sense": [sense(&["pn"], &["I", "me"])] },
            // Common words for the app's Learn check (a made-up list of them).
            { "id": "1169870", "kanji": [kanji("飲む", true)], "kana": [kana("のむ", true)], "sense": [sense(&["v5m", "vt"], &["to drink", "to gulp", "to swallow"]), sense(&["v5m", "vt"], &["to smoke (tobacco)"])] },
            { "id": "1387210", "kanji": [kanji("水", true)], "kana": [kana("みず", true)], "sense": [sense(&["n"], &["water", "cold water"]), sense(&["n"], &["fluid (esp. in an animal tissue)", "liquid"])] },
            { "id": "1522150", "kanji": [kanji("本", true)], "kana": [kana("ほん", true)], "sense": [sense(&["n"], &["book", "volume", "script"])] },
            { "id": "1259290", "kanji": [kanji("見る", true)], "kana": [kana("みる", true)], "sense": [sense(&["v1", "vt"], &["to see", "to look", "to watch", "to view"]), sense(&["v1", "vt"], &["to examine", "to look over"])] },
            { "id": "1578850", "kanji": [kanji("行く", true)], "kana": [kana("いく", true)], "sense": [sense(&["v5k-s", "vi"], &["to go", "to move (towards)", "to head (towards)"]), sense(&["v5k-s", "vi"], &["to proceed", "to take place"])] },
            { "id": "1166980", "kanji": [kanji("犬", true)], "kana": [kana("いぬ", true)], "sense": [sense(&["n"], &["dog"])] },
            { "id": "1206900", "kanji": [kanji("学校", true)], "kana": [kana("がっこう", true)], "sense": [sense(&["n"], &["school"])] },
            { "id": "1387990", "kanji": [kanji("先生", true)], "kana": [kana("せんせい", true)], "sense": [sense(&["n"], &["teacher", "instructor", "master"]), sense(&["n", "suf"], &["doctor"])] },
            { "id": "1171100", "kanji": [kanji("雨", true)], "kana": [kana("あめ", true)], "sense": [sense(&["n"], &["rain"])] },
            { "id": "1220960", "kanji": [kanji("聞く", true)], "kana": [kana("きく", true)], "sense": [sense(&["v5k", "vt"], &["to hear"]), sense(&["v5k", "vt"], &["to listen (to music, etc.)"]), sense(&["v5k", "vt"], &["to ask", "to enquire"])] },
        ]
    })
}

const SVG_KANJI: &str = r##"<svg id="z39135" class="acjk" viewBox="0 0 1024 1024" xmlns="http://www.w3.org/2000/svg">
<path id="z39135d1" d="M321 387C393 314 452 220 501 153Z"/>
<path id="z39135d2" d="M501 153C571 239 651 328 741 418Z"/>
<defs><clipPath id="z39135c1"><use href="#z39135d1"/></clipPath><clipPath id="z39135c2"><use href="#z39135d2"/></clipPath></defs>
<path style="--d:1s;" pathLength="3333" clip-path="url(#z39135c1)" d="M454 53L492 97L359 308"/>
<path style="--d:2s;" pathLength="3333" clip-path="url(#z39135c2)" d="M510 141L772 385L960 409"/>
</svg>"##;

/// 十, as animCJK draws it: the horizontal stroke, then the vertical.
const SVG_TEN: &str = r##"<svg id="z21313" class="acjk" viewBox="0 0 1024 1024" xmlns="http://www.w3.org/2000/svg">
<path id="z21313d1" d="M110 470L914 470L914 530L110 530Z"/>
<path id="z21313d2" d="M482 110L542 110L542 930L482 930Z"/>
<defs><clipPath id="z21313c1"><use href="#z21313d1"/></clipPath><clipPath id="z21313c2"><use href="#z21313d2"/></clipPath></defs>
<path style="--d:1s;" pathLength="3333" clip-path="url(#z21313c1)" d="M130 500L512 500L894 500"/>
<path style="--d:2s;" pathLength="3333" clip-path="url(#z21313c2)" d="M512 130L512 520L512 910"/>
</svg>"##;

const SVG_KANA: &str = r##"<svg id="z12354" class="acjk" viewBox="0 0 1024 1024">
<path id="z12354d1" d="M660 211C637 211 616 221 597 232Z"/>
<path id="z12354d2" d="M334 128C328 130 318 134 320 143Z"/>
<path id="z12354d3a" d="M559 431C556 431 552 435 555 438Z"/>
<path id="z12354d3b" d="M602 484C565 485 528 489 492 494Z"/>
<path style="--d:1s;" pathLength="3333" clip-path="url(#z12354c1)" d="M174 258L251 308L440 306"/>
<path style="--d:2s;" pathLength="3333" clip-path="url(#z12354c2)" d="M331 137L420 185"/>
<path style="--d:3s;" pathLength="3333" clip-path="url(#z12354c3a)" d="M570 440L610 484L460 727"/>
<path style="--d:3s;" pathLength="3333" clip-path="url(#z12354c3b)" d="M-170 442L-210 484"/>
</svg>"##;

fn lex(surface: &str, lemma: &str, kana: &str, accent: &str, pos1: &str) -> String {
    let mut row = vec!["*".to_string(); 33];
    row[0] = surface.into();
    row[4] = pos1.into();
    row[5] = "一般".into();
    row[10] = kana.into();
    row[11] = lemma.into();
    row[14] = surface.into();
    row[15] = kana.into();
    row[25] = kana.into();
    row[28] = if accent.contains(',') {
        format!("\"{accent}\"")
    } else {
        accent.into()
    };
    row[31] = format!("{}", surface.len());
    row[32] = format!("{}", lemma.len());
    row.join(",")
}

/// The fixture's sources, in remlang's `assets/resources` layout.
pub fn write_sources(dir: &Path) {
    let w = |rel: &str, text: &str| {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    };
    w(
        "jmdict-simplified/jmdict-examples-eng-3.6.2.json",
        &jmdict().to_string(),
    );
    w(
        "jmdict-simplified/kanjidic2-en-3.6.2.json",
        &serde_json::json!({ "version": "3.6.2", "dictDate": "2026-03-23", "databaseVersion": "2026-82", "characters": [
            { "literal": "十", "radicals": [{ "type": "classical", "value": 24 }], "misc": { "grade": 1, "strokeCounts": [2], "frequency": 22, "jlptLevel": 4 },
              "readingMeaning": { "groups": [{ "readings": [{ "type": "ja_on", "value": "ジュウ" }, { "type": "ja_kun", "value": "とお" }], "meanings": [{ "lang": "en", "value": "ten" }] }], "nanori": [] } },
            { "literal": "食", "radicals": [{ "type": "classical", "value": 184 }], "misc": { "grade": 2, "strokeCounts": [9], "frequency": 328, "jlptLevel": 4 },
              "readingMeaning": { "groups": [{ "readings": [{ "type": "pinyin", "value": "shi2" }, { "type": "ja_on", "value": "ショク" }, { "type": "ja_kun", "value": "た.べる" }], "meanings": [{ "lang": "en", "value": "eat" }, { "lang": "fr", "value": "manger" }] }], "nanori": ["ぐい"] } }
        ]})
        .to_string(),
    );
    w(
        "jmdict-simplified/kradfile-3.6.2.json",
        r#"{"version":"3.6.2","kanji":{"食":["人","良"]}}"#,
    );
    let lex_rows = [
        lex("食べる", "食べる", "タベル", "2", "動詞"),
        lex("箸", "箸", "ハシ", "1", "名詞"),
        lex("橋", "橋", "ハシ", "2", "名詞"),
        lex("テレビ", "テレビ", "テレビ", "1", "名詞"),
        lex("飲む", "飲む", "ノム", "1", "動詞"),
        lex("水", "水", "ミズ", "0", "名詞"),
        lex("本", "本", "ホン", "1", "名詞"),
        lex("見る", "見る", "ミル", "1", "動詞"),
        lex("行く", "行く", "イク", "0", "動詞"),
        lex("犬", "犬", "イヌ", "2", "名詞"),
        lex("学校", "学校", "ガッコウ", "0", "名詞"),
        lex("先生", "先生", "センセイ", "3", "名詞"),
        lex("雨", "雨", "アメ", "1", "名詞"),
        lex("聞く", "聞く", "キク", "0", "動詞"),
        // A proper-noun row the hardening keeps off 酒.
        lex("酒", "サケ", "サケ", "1", "名詞"),
    ];
    let mut lex_text = lex_rows.join("\n");
    lex_text.push('\n');
    // The proper-noun row needs pos2 固有名詞.
    let lex_text = lex_text.replacen("酒,*,*,*,名詞,一般", "酒,*,*,*,名詞,固有名詞", 1);
    w("unidic-cwj-3.1.1/lex_3_1.csv", &lex_text);
    w(
        "kanjium/accents.txt",
        "酒\tさけ\t0\n箸\tはし\t1\nお酒\tおさけ\t0\n",
    );
    w("animCJK/svgsJa/39135.svg", SVG_KANJI);
    w("animCJK/svgsJa/21313.svg", SVG_TEN);
    w("animCJK/svgsJaKana/12354.svg", SVG_KANA);
    w(
        "animCJK/README.animCJK.md",
        "# AnimCJK\n\n2026/03/09\n- something\n",
    );
    w(
        "tubelex/tubelex-ja-310.tsv",
        "word\tcount\tvideos\tchannels\nする\t100\t1\t1\n行く\t90\t1\t1\n見る\t80\t1\t1\n食べる\t50\t1\t1\n先生\t45\t1\t1\nテレビ\t40\t1\t1\n[TOTAL]\t405\t1\t1\n",
    );
}

