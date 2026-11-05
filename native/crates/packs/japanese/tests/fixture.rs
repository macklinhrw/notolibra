//! The fixture pack (`pack_japanese::fixture`, hand-made source snippets),
//! so the builder, the reader, lookup, kanji, examples and the linker are
//! tested without the 800 MB of real sources. Rows given to the linker are
//! made up.

use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

use pack_japanese::fixture::{ENTRIES, write_sources};

use pack_japanese::builder::{Sources, build};
use pack_japanese::{Decision, ListRow, Pack, PitchSource, Reason};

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
        assert_eq!(report.meta.counts.entries, ENTRIES);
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
    assert_eq!(json["frequencyRank"], 4);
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
