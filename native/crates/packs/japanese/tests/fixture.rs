//! A tiny pack built from hand-made source snippets (JMdict-shaped entries,
//! a few UniDic and Kanjium lines, two animCJK-shaped SVGs), so the builder,
//! the reader, lookup, kanji, examples and the linker are tested without the
//! 800 MB of real sources. Rows given to the linker are made up.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use pack_japanese::builder::{Sources, build};
use pack_japanese::{Decision, ListRow, Pack, PitchSource, Reason};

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

fn write_sources(dir: &Path) {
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
    w("animCJK/svgsJaKana/12354.svg", SVG_KANA);
    w(
        "animCJK/README.animCJK.md",
        "# AnimCJK\n\n2026/03/09\n- something\n",
    );
    w(
        "tubelex/tubelex-ja-310.tsv",
        "word\tcount\tvideos\tchannels\nする\t100\t1\t1\n食べる\t50\t1\t1\nテレビ\t40\t1\t1\n[TOTAL]\t190\t1\t1\n",
    );
}

fn pack() -> &'static Pack {
    static PACK: OnceLock<Pack> = OnceLock::new();
    PACK.get_or_init(|| {
        let dir: PathBuf =
            std::env::temp_dir().join(format!("pack-japanese-fixture-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        write_sources(&dir.join("resources"));
        let sources = Sources::from_resources(&dir.join("resources")).unwrap();
        assert!(sources.kana_svgs.is_some());
        let out = dir.join("japanese.pack");
        let report = build(&sources, &out, &mut |_| {}).unwrap();
        assert_eq!(report.meta.counts.entries, 9);
        Pack::open(&out).unwrap()
    })
}

#[test]
fn provenance_names_every_source_with_a_hash() {
    let m = pack().meta();
    assert_eq!(m.sources.len(), 8);
    assert!(
        m.sources
            .iter()
            .all(|s| s.sha256.len() == 64 && !s.license.is_empty())
    );
    let jm = &m.sources[0];
    assert_eq!(jm.version.as_deref(), Some("jmdict-simplified 3.6.2"));
    assert_eq!(jm.date.as_deref(), Some("2026-03-23"));
    assert!(
        m.sources
            .iter()
            .any(|s| s.version.as_deref() == Some("changelog 2026-03-09"))
    );
}

#[test]
fn lookup_by_kanji_kana_and_romaji() {
    let p = pack();
    let e = &p.lookup("食べる")[0];
    assert_eq!(e.id, "1358280");
    assert_eq!(e.sense.len(), 2);
    assert!(
        e.sense.iter().all(|s| s.examples.is_empty()),
        "lookup leaves examples out"
    );
    assert_eq!(p.lookup("たべる")[0].id, "1358280");
    assert_eq!(p.lookup("taberu")[0].id, "1358280");
    assert_eq!(p.lookup("タベル")[0].id, "1358280");
    assert_eq!(p.lookup("terebi")[0].id, "1078970");
    // Both はし, the commoner (by frequency, then id) first; neither is ranked here.
    let hashi: Vec<String> = p.lookup("はし").into_iter().map(|e| e.id).collect();
    assert_eq!(hashi, vec!["1365580", "1489980"]);
    assert!(p.lookup("ねこ").is_empty());
    assert!(p.lookup("").is_empty());
    assert_eq!(p.entry("jmdict-1157170").unwrap().kana[0].text, "する");
    // The JSON is jmdict-simplified's shape.
    let json = serde_json::to_value(e).unwrap();
    assert_eq!(json["sense"][0]["partOfSpeech"][0], "v1");
    assert_eq!(json["sense"][0]["gloss"][0]["text"], "to eat");
    assert_eq!(json["frequencyRank"], 2);
}

#[test]
fn pitch_merges_unidic_then_kanjium() {
    let p = pack();
    let taberu = &p.lookup("食べる")[0];
    assert_eq!(taberu.pitch.len(), 1);
    assert_eq!(
        (
            taberu.pitch[0].drop,
            taberu.pitch[0].mora,
            taberu.pitch[0].source
        ),
        (2, 3, PitchSource::Unidic)
    );
    assert_eq!(
        taberu.pitch[0].pattern,
        Some(pack_japanese::PitchPattern::Nakadaka)
    );
    // 箸 has UniDic's accent, so Kanjium's is not added.
    let hashi = p.entry("1365580").unwrap();
    assert_eq!(
        hashi
            .pitch
            .iter()
            .map(|a| (a.drop, a.source))
            .collect::<Vec<_>>(),
        vec![(1, PitchSource::Unidic)]
    );
    // 酒: UniDic's only row is a proper noun, refused; Kanjium fills in.
    let sake = p.entry("1607950").unwrap();
    assert_eq!(
        sake.pitch
            .iter()
            .map(|a| (a.drop, a.source))
            .collect::<Vec<_>>(),
        vec![(0, PitchSource::Kanjium)]
    );
    assert_eq!(sake.pitch_for("サケ").len(), 1);
    assert_eq!(p.meta().pitch.unidic.rejected_pos_mismatch_rows, 1);
}

#[test]
fn kanji_and_kana_strokes() {
    let p = pack();
    let k = p.kanji('食').unwrap();
    assert_eq!(k.meanings, vec!["eat"]);
    assert_eq!(k.on, vec!["ショク"]);
    assert_eq!(k.kun, vec!["た.べる"]);
    assert_eq!(
        (k.stroke_count, k.grade, k.jlpt, k.frequency, k.radical),
        (Some(9), Some(2), Some(4), Some(328), Some(184))
    );
    assert_eq!(k.components, vec!["人", "良"]);
    assert_eq!(k.strokes.len(), 2);
    assert_eq!(k.strokes[0].median, vec![[454, 53], [492, 97], [359, 308]]);
    assert!(k.strokes[1].outline[0].starts_with("M501 153"));
    let a = p.kanji('あ').unwrap();
    assert_eq!(a.stroke_count, Some(3));
    assert_eq!(
        a.strokes[2].outline.len(),
        2,
        "あ's third stroke is split in two"
    );
    assert_eq!(a.strokes[2].median[0], [570, 440]);
    assert!(p.kanji('猫').is_none());
}

#[test]
fn examples_for_a_sense_then_by_the_word() {
    let p = pack();
    let linked = p.examples("1358280", 0);
    assert_eq!(linked.len(), 1);
    assert_eq!(
        (
            linked[0].japanese.as_str(),
            linked[0].english.as_str(),
            linked[0].source.as_str()
        ),
        ("朝ご飯を食べました。", "I ate breakfast.", "jmdict")
    );
    // Sense 1 has none of its own: sentences with the word's stem, sense unknown.
    let by_word = p.examples("1358280", 1);
    assert_eq!(by_word.len(), 1);
    assert_eq!(by_word[0].source, "tatoeba-word");
    assert!(p.examples("1358280", 9).is_empty());
    assert!(p.examples("1365580", 0).is_empty());
}

fn row(word: &str, reading: Option<&str>, gloss: Option<&str>, pos: Option<&str>) -> ListRow {
    ListRow {
        word: word.into(),
        reading: reading.map(Into::into),
        gloss: gloss.map(Into::into),
        part_of_speech: pos.map(Into::into),
    }
}

#[test]
fn linker_takes_sure_matches_by_sense() {
    let p = pack();
    match p.link(&row(
        "食べる",
        Some("たべる"),
        Some("to eat"),
        Some("ru-Vt"),
    )) {
        Decision::Sure {
            id,
            senses,
            candidate,
        } => {
            assert_eq!((id.as_str(), senses), ("1358280", vec![0]));
            assert!(candidate.confidence > 0.8);
        }
        other => panic!("{other:?}"),
    }
    // A later sense of する, by its own wording.
    match p.link(&row("する", None, Some("to put on [a tie]"), None)) {
        Decision::Sure { id, senses, .. } => {
            assert_eq!((id.as_str(), senses), ("1157170", vec![3]))
        }
        other => panic!("{other:?}"),
    }
    // Two parts, two senses.
    match p.link(&row("する", None, Some("to do; to act as"), None)) {
        Decision::Sure { senses, .. } => assert_eq!(senses, vec![0, 2]),
        other => panic!("{other:?}"),
    }
    // The gloss picks one of two words read はし.
    match p.link(&row("はし", None, Some("chopsticks"), Some("N"))) {
        Decision::Sure { id, .. } => assert_eq!(id, "1365580"),
        other => panic!("{other:?}"),
    }
    // List spellings: (お)酒 and あいさつ（を）する.
    match p.link(&row("(お)酒", Some("(お)さけ"), Some("alcohol"), None)) {
        Decision::Sure { id, .. } => assert_eq!(id, "1270190"),
        other => panic!("{other:?}"),
    }
    match p.link(&row(
        "あいさつ（を）する",
        None,
        Some("to greet [person に]"),
        None,
    )) {
        Decision::Sure { id, senses, .. } => {
            assert_eq!((id.as_str(), senses), ("1586910", vec![0]))
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn linker_never_falls_back_to_every_sense() {
    let p = pack();
    // Its gloss covers both senses: not sure.
    assert!(matches!(
        p.link(&row("食べる", None, Some("to eat; to live on"), None)),
        Decision::Uncertain {
            reason: Reason::EverySense,
            ..
        }
    ));
    // No gloss and two senses: not sure.
    assert!(matches!(
        p.link(&row("食べる", Some("たべる"), None, None)),
        Decision::Uncertain {
            reason: Reason::NoGloss,
            ..
        }
    ));
    // No gloss but one sense, one entry: sure, sense 0.
    match p.link(&row("テレビ", None, None, None)) {
        Decision::Sure { id, senses, .. } => {
            assert_eq!((id.as_str(), senses), ("1078970", vec![0]))
        }
        other => panic!("{other:?}"),
    }
    // A gloss that matches nothing: candidates, not a guess.
    match p.link(&row("はし", None, Some("edge of the table"), None)) {
        Decision::Uncertain { reason, candidates } => {
            assert_eq!(reason, Reason::WeakGloss);
            assert_eq!(candidates.len(), 2);
            assert!(candidates.iter().all(|c| c.matched.is_empty()));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        p.link(&row("猫", Some("ねこ"), Some("cat"), None)),
        Decision::NoMatch
    );
    // Slots and notes are left out: "私Noun [formal]".
    match p.link(&row("私Noun [formal]", Some("わたし"), Some("I; me"), None)) {
        Decision::Sure { id, senses, .. } => {
            assert_eq!((id.as_str(), senses), ("1311110", vec![0]))
        }
        other => panic!("{other:?}"),
    }
}
