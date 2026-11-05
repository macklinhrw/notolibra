//! The pack builder: reads the pinned upstream sources and writes the one
//! pack file. A port of remlang's Japanese seed
//! (`scripts/seed/languages/ja/index.ts`), without remlang, Node or a
//! database: the builder reads only the files it is given.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

use crate::format::{self, Writer};
use crate::meta::{Counts, Meta, PitchReport, SourceInfo};
use crate::model::{Character, Entry, PitchAccent, PitchSource, Stroke};
use crate::pitch::{self, EntryIndex};

/// Entries per compressed chunk, and characters per chunk.
pub const ENTRIES_PER_CHUNK: usize = 64;
pub const CHARACTERS_PER_CHUNK: usize = 32;
pub const EXAMPLES_PER_CHUNK: usize = 2048;

/// The source files a pack is built from.
#[derive(Clone, Debug)]
pub struct Sources {
    /// jmdict-simplified's JMdict with examples (`jmdict-examples-eng-*.json`),
    /// or without (`jmdict-eng-*.json`).
    pub jmdict: PathBuf,
    pub kanjidic: PathBuf,
    pub kradfile: PathBuf,
    /// UniDic CWJ's `lex_3_1.csv`.
    pub unidic_lex: PathBuf,
    /// Kanjium's `accents.txt`.
    pub kanjium: PathBuf,
    /// animCJK's `svgsJa` folder.
    pub anim_cjk: PathBuf,
    /// animCJK's README, for its last changelog date (the version).
    pub anim_cjk_readme: Option<PathBuf>,
    /// animCJK's `svgsJaKana` folder.
    pub kana_svgs: Option<PathBuf>,
    /// The kana folder's version (an animCJK commit).
    pub kana_version: Option<String>,
    /// TUBELEX's `tubelex-ja-310.tsv`.
    pub tubelex: PathBuf,
    /// Tatoeba Japanese–English sentence pairs (TSV: id, Japanese, id, English).
    pub tatoeba: Option<PathBuf>,
}

impl Sources {
    /// The layout of remlang's `assets/resources` (and of the test fixture):
    /// `jmdict-simplified/`, `unidic-cwj-3.1.1/`, `kanjium/`, `animCJK/svgsJa`,
    /// `tubelex/`; `animCJK/svgsJaKana` when present.
    pub fn from_resources(dir: &Path) -> io::Result<Sources> {
        let jd = dir.join("jmdict-simplified");
        let pick = |prefix: &str| -> io::Result<PathBuf> {
            let mut found: Vec<PathBuf> = fs::read_dir(&jd)?
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with(prefix) && n.ends_with(".json"))
                })
                .collect();
            found.sort();
            found.pop().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("no {prefix}*.json in {}", jd.display()),
                )
            })
        };
        let jmdict = pick("jmdict-examples-eng-").or_else(|_| pick("jmdict-eng-3"))?;
        let kana = dir.join("animCJK/svgsJaKana");
        let readme = dir.join("animCJK/README.animCJK.md");
        let tatoeba = dir.join("tatoeba/jpn-eng.tsv");
        Ok(Sources {
            jmdict,
            kanjidic: pick("kanjidic2-en-")?,
            kradfile: pick("kradfile-")?,
            unidic_lex: dir.join("unidic-cwj-3.1.1/lex_3_1.csv"),
            kanjium: dir.join("kanjium/accents.txt"),
            anim_cjk: dir.join("animCJK/svgsJa"),
            anim_cjk_readme: readme.exists().then_some(readme),
            kana_svgs: kana.is_dir().then_some(kana),
            kana_version: None,
            tubelex: dir.join("tubelex/tubelex-ja-310.tsv"),
            tatoeba: tatoeba.exists().then_some(tatoeba),
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JmdictFile {
    version: String,
    #[serde(default)]
    dict_date: String,
    words: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KanjidicFile {
    version: String,
    #[serde(default)]
    dict_date: String,
    #[serde(default)]
    database_version: String,
    characters: Vec<KdChar>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KdChar {
    literal: String,
    #[serde(default)]
    radicals: Vec<KdTyped<u32>>,
    #[serde(default)]
    misc: KdMisc,
    #[serde(default)]
    reading_meaning: Option<KdReadingMeaning>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct KdMisc {
    grade: Option<u8>,
    #[serde(default)]
    stroke_counts: Vec<u8>,
    frequency: Option<u16>,
    jlpt_level: Option<u8>,
}

#[derive(Deserialize)]
struct KdTyped<T> {
    #[serde(rename = "type")]
    kind: String,
    value: T,
}

#[derive(Deserialize)]
struct KdReadingMeaning {
    #[serde(default)]
    groups: Vec<KdGroup>,
    #[serde(default)]
    nanori: Vec<String>,
}

#[derive(Deserialize)]
struct KdGroup {
    #[serde(default)]
    readings: Vec<KdTyped<String>>,
    #[serde(default)]
    meanings: Vec<KdMeaning>,
}

#[derive(Deserialize)]
struct KdMeaning {
    lang: String,
    value: String,
}

#[derive(Deserialize)]
struct KradFile {
    version: String,
    kanji: BTreeMap<String, Vec<String>>,
}

/// What a build made, for the builder's log.
#[derive(Clone, Debug)]
pub struct Report {
    pub meta: Meta,
    pub bytes: u64,
    pub seconds: f64,
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A folder's hash: SHA-256 of its `.svg` files' "name\tsha256\n" lines, by name.
pub fn sha256_svg_dir(dir: &Path) -> io::Result<(String, usize)> {
    let mut names: Vec<String> = fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".svg"))
        .collect();
    names.sort();
    let mut hasher = Sha256::new();
    for n in &names {
        let h = hex(&Sha256::digest(fs::read(dir.join(n))?));
        hasher.update(format!("{n}\t{h}\n").as_bytes());
    }
    Ok((hex(&hasher.finalize()), names.len()))
}

fn lines(path: &Path) -> io::Result<impl Iterator<Item = String>> {
    let reader = BufReader::with_capacity(1 << 20, File::open(path)?);
    Ok(reader
        .lines()
        .map_while(Result::ok)
        .map(|l| l.trim_end_matches('\r').to_string()))
}

/// Today, as YYYY-MM-DD (UTC).
pub fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let days = secs.div_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

/// TUBELEX: word → rank by first appearance (remlang's `buildTubelexLookup`).
fn tubelex_ranks(path: &Path) -> io::Result<HashMap<String, u32>> {
    let mut ranks = HashMap::new();
    let mut rank = 0;
    for line in lines(path)? {
        if line.is_empty() || line.starts_with("word\t") {
            continue;
        }
        let word = line.split('\t').next().unwrap_or("");
        if word.is_empty() || word == "[TOTAL]" || ranks.contains_key(word) {
            continue;
        }
        rank += 1;
        ranks.insert(word.to_string(), rank);
    }
    Ok(ranks)
}

/// The best (lowest) rank of any of the entry's forms (remlang's
/// `getBestTubelexMatch`), each also tried NFKC-normalized and lowercased
/// as TUBELEX's words are.
fn best_rank(entry: &Entry, ranks: &HashMap<String, u32>) -> Option<u32> {
    entry
        .kanji
        .iter()
        .map(|k| k.text.as_str())
        .chain(entry.kana.iter().map(|k| k.text.as_str()))
        .flat_map(|f| {
            [
                ranks.get(f).copied(),
                ranks
                    .get(&f.nfkc().collect::<String>().to_lowercase())
                    .copied(),
            ]
        })
        .flatten()
        .min()
}

type Median = Vec<[i32; 2]>;

/// One animCJK SVG's strokes, in order.
pub fn parse_anim_cjk_svg(svg: &str) -> Vec<Stroke> {
    // stroke number → parts (suffix, outline d) and (suffix, median)
    let mut outlines: BTreeMap<u32, Vec<(String, String)>> = BTreeMap::new();
    let mut medians: BTreeMap<u32, Vec<(String, Median)>> = BTreeMap::new();
    let mut rest = svg;
    while let Some(start) = rest.find("<path") {
        let after = &rest[start..];
        let end = after.find('>').unwrap_or(after.len());
        let tag = &after[..end];
        rest = &after[end..];
        let attr = |name: &str| -> Option<&str> {
            let key = format!(" {name}=\"");
            let i = tag.find(&key)? + key.len();
            let j = tag[i..].find('"')? + i;
            Some(&tag[i..j])
        };
        let Some(d) = attr("d") else { continue };
        if let Some(clip) = attr("clip-path") {
            // url(#z39135c3a)
            let id = clip.trim_start_matches("url(#").trim_end_matches(')');
            if let Some((n, suffix)) = stroke_number(id, 'c') {
                medians
                    .entry(n)
                    .or_default()
                    .push((suffix, parse_median(d)));
            }
        } else if let Some(id) = attr("id")
            && let Some((n, suffix)) = stroke_number(id, 'd')
        {
            outlines.entry(n).or_default().push((suffix, d.to_string()));
        }
    }
    outlines
        .into_iter()
        .map(|(n, mut parts)| {
            parts.sort();
            let mut meds = medians.remove(&n).unwrap_or_default();
            meds.sort_by(|a, b| a.0.cmp(&b.0));
            Stroke {
                outline: parts.into_iter().map(|(_, d)| d).collect(),
                median: meds.into_iter().next().map(|(_, m)| m).unwrap_or_default(),
            }
        })
        .collect()
}

/// `z39135d3a` → (3, "a") for kind `d`.
fn stroke_number(id: &str, kind: char) -> Option<(u32, String)> {
    let body = id.strip_prefix('z')?;
    let digits_end = body.find(|c: char| !c.is_ascii_digit())?;
    let tail = &body[digits_end..];
    let tail = tail.strip_prefix(kind)?;
    let n_end = tail
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(tail.len());
    let n = tail[..n_end].parse().ok()?;
    Some((n, tail[n_end..].to_string()))
}

/// A median's points from `M x y L x y …` (H and V too; for curves, their end points).
pub fn parse_median(d: &str) -> Vec<[i32; 2]> {
    let mut points: Vec<[i32; 2]> = Vec::new();
    let mut command = 'M';
    let mut numbers: Vec<f32> = Vec::new();
    let flush = |command: char, numbers: &mut Vec<f32>, points: &mut Vec<[i32; 2]>| {
        let last = points.last().copied().unwrap_or([0, 0]);
        match command.to_ascii_uppercase() {
            'H' => numbers
                .iter()
                .for_each(|x| points.push([*x as i32, last[1]])),
            'V' => numbers
                .iter()
                .for_each(|y| points.push([last[0], *y as i32])),
            'M' | 'L' => numbers
                .chunks(2)
                .filter(|c| c.len() == 2)
                .for_each(|c| points.push([c[0] as i32, c[1] as i32])),
            _ => {
                if numbers.len() >= 2 {
                    let n = numbers.len();
                    points.push([numbers[n - 2] as i32, numbers[n - 1] as i32]);
                }
            }
        }
        numbers.clear();
    };
    let mut token = String::new();
    for c in d.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() || c == '.' || (c == '-' && token.is_empty()) {
            token.push(c);
            continue;
        }
        if !token.is_empty() {
            if let Ok(v) = token.parse() {
                numbers.push(v);
            }
            token.clear();
        }
        if c == '-' {
            token.push(c);
        } else if c.is_ascii_alphabetic() {
            flush(command, &mut numbers, &mut points);
            command = c;
        }
    }
    flush(command, &mut numbers, &mut points);
    points
}

fn svg_strokes(dir: &Path) -> io::Result<BTreeMap<u32, Vec<Stroke>>> {
    let mut out = BTreeMap::new();
    for e in fs::read_dir(dir)? {
        let e = e?;
        let name = e.file_name().into_string().unwrap_or_default();
        let Some(cp) = name
            .strip_suffix(".svg")
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let strokes = parse_anim_cjk_svg(&fs::read_to_string(e.path())?);
        if !strokes.is_empty() {
            out.insert(cp, strokes);
        }
    }
    Ok(out)
}

/// The first changelog date in animCJK's README ("2026/03/09").
fn anim_cjk_date(readme: &Path) -> Option<String> {
    let text = fs::read_to_string(readme).ok()?;
    text.lines()
        .map(|l| l.trim().trim_end_matches(':'))
        .find(|l| {
            l.len() == 10
                && l.as_bytes()[4] == b'/'
                && l.as_bytes()[7] == b'/'
                && l.chars().filter(|c| c.is_ascii_digit()).count() == 8
        })
        .map(|l| l.replace('/', "-"))
}

/// An example in the by-word pool: Japanese, English, Tatoeba id.
pub type PoolExample = (String, String, String);

pub fn build(sources: &Sources, out: &Path, log: &mut dyn FnMut(&str)) -> io::Result<Report> {
    let started = Instant::now();
    let mut infos = Vec::new();
    let step = |what: &str, log: &mut dyn FnMut(&str)| {
        log(&format!(
            "[{:>6.1}s] {what}",
            started.elapsed().as_secs_f64()
        ))
    };

    let sha = |p: &Path| sha256_file(p);

    // JMdict.
    step("reading JMdict", log);
    let jm: JmdictFile = serde_json::from_reader(BufReader::with_capacity(
        1 << 20,
        File::open(&sources.jmdict)?,
    ))
    .map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: {e}", sources.jmdict.display()),
        )
    })?;
    let with_examples = jm
        .words
        .iter()
        .any(|w| w.sense.iter().any(|s| !s.examples.is_empty()));
    infos.push(SourceInfo {
        name: if with_examples {
            "JMdict (English, with examples), via jmdict-simplified".into()
        } else {
            "JMdict (English), via jmdict-simplified".into()
        },
        file: file_name(&sources.jmdict),
        version: Some(format!("jmdict-simplified {}", jm.version)),
        date: Some(jm.dict_date.clone()).filter(|d| !d.is_empty()),
        sha256: sha(&sources.jmdict)?,
        url: "https://github.com/scriptin/jmdict-simplified".into(),
        license: "CC BY-SA 4.0 (EDRDG licence)".into(),
    });
    let mut words = jm.words;
    words.sort_by_key(|w| w.id.parse::<u64>().unwrap_or(u64::MAX));

    // Pitch: UniDic first, Kanjium for the entries UniDic doesn't cover.
    step("merging UniDic pitch accents", log);
    let index = EntryIndex::new(&words);
    let unidic = pitch::import_unidic(lines(&sources.unidic_lex)?, &words, Some(&index), None);
    infos.push(SourceInfo {
        name: "UniDic Contemporary Written Japanese (accents only)".into(),
        file: file_name(&sources.unidic_lex),
        version: Some("3.1.1".into()),
        date: None,
        sha256: sha(&sources.unidic_lex)?,
        url: "https://clrd.ninjal.ac.jp/unidic_archive/cwj/3.1.1/".into(),
        license: "BSD-3-Clause".into(),
    });
    step("merging Kanjium pitch accents", log);
    let covered: HashSet<String> = unidic.rows.iter().map(|r| r.entry_id.clone()).collect();
    let kanjium = pitch::import_kanjium(
        lines(&sources.kanjium)?,
        &words,
        Some(&index),
        Some(&covered),
    );
    infos.push(SourceInfo {
        name: "Kanjium pitch accents".into(),
        file: file_name(&sources.kanjium),
        version: None,
        date: None,
        sha256: sha(&sources.kanjium)?,
        url: "https://github.com/mifunetoshiro/kanjium".into(),
        license: "CC BY-SA 4.0".into(),
    });
    drop(index);
    let forms: HashMap<String, (String, String)> = words
        .iter()
        .map(|w| {
            (
                w.id.clone(),
                (w.headword().to_string(), w.first_reading().to_string()),
            )
        })
        .collect();
    let tagged: Vec<(pitch::PitchRow, bool)> = unidic
        .rows
        .iter()
        .cloned()
        .map(|r| (r, true))
        .chain(kanjium.rows.iter().cloned().map(|r| (r, false)))
        .collect();
    let audit = pitch::audit(&tagged, &forms, 25);
    drop(tagged);
    let mut by_entry: HashMap<String, Vec<(u8, u8, u8, PitchAccent)>> = HashMap::new();
    for (rows, source, rank) in [
        (&unidic.rows, PitchSource::Unidic, 0u8),
        (&kanjium.rows, PitchSource::Kanjium, 1u8),
    ] {
        for r in rows.iter() {
            by_entry.entry(r.entry_id.clone()).or_default().push((
                rank,
                r.accent_order,
                r.accent_number,
                PitchAccent {
                    reading: r.reading.clone(),
                    form: r.surface_form.clone(),
                    drop: r.accent_number,
                    mora: r.mora_count,
                    pattern: r.accent_pattern,
                    source,
                },
            ));
        }
    }
    let pitch_report = PitchReport {
        unidic: unidic.stats,
        kanjium: kanjium.stats,
        audit,
    };

    // Frequency.
    step("ranking by TUBELEX frequency", log);
    let ranks = tubelex_ranks(&sources.tubelex)?;
    infos.push(SourceInfo {
        name: "TUBELEX Japanese word frequency (UniDic 3.1.0 segmentation)".into(),
        file: file_name(&sources.tubelex),
        version: Some("tubelex-ja-310".into()),
        date: None,
        sha256: sha(&sources.tubelex)?,
        url: "https://github.com/naist-nlp/tubelex".into(),
        license: "BSD-3-Clause".into(),
    });

    let mut pitched = 0;
    for w in &mut words {
        w.frequency_rank = best_rank(w, &ranks);
        if let Some(mut rows) = by_entry.remove(&w.id) {
            // remlang's primary order (UniDic before Kanjium, then accent
            // order, then number), with the entry's own reading order first so
            // a word's main reading comes before its rare ones (六: ろく, む).
            let kana: Vec<String> = w
                .kana
                .iter()
                .map(|k| crate::kana::katakana_to_hiragana(&k.text))
                .collect();
            let reading_rank = |r: &str| kana.iter().position(|k| k == r).unwrap_or(usize::MAX);
            rows.sort_by_key(|(rank, order, number, p)| {
                (*rank, reading_rank(&p.reading), *order, *number)
            });
            let mut seen = HashSet::new();
            for (_, _, _, p) in rows {
                if seen.insert((p.reading.clone(), p.drop, p.source)) {
                    w.pitch.push(p);
                }
            }
            pitched += 1;
        }
    }
    drop(ranks);

    // Examples: the by-word pool, every JMdict example once, then Tatoeba.
    step("collecting examples", log);
    let mut pool: Vec<PoolExample> = Vec::new();
    let mut seen_examples = HashSet::new();
    let mut sense_examples = 0usize;
    for w in &words {
        for s in &w.sense {
            for e in &s.examples {
                sense_examples += 1;
                let ja = e
                    .sentences
                    .iter()
                    .find(|x| x.lang == "jpn")
                    .map(|x| x.text.clone())
                    .unwrap_or_default();
                let en = e
                    .sentences
                    .iter()
                    .find(|x| x.lang == "eng")
                    .map(|x| x.text.clone())
                    .unwrap_or_default();
                if !ja.is_empty() && seen_examples.insert(ja.clone()) {
                    pool.push((ja, en, e.source.value.clone()));
                }
            }
        }
    }
    if let Some(path) = &sources.tatoeba {
        for line in lines(path)? {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 4 && !cols[1].is_empty() && seen_examples.insert(cols[1].to_string()) {
                pool.push((
                    cols[1].to_string(),
                    cols[3].to_string(),
                    cols[0].to_string(),
                ));
            }
        }
        infos.push(SourceInfo {
            name: "Tatoeba Japanese–English sentence pairs".into(),
            file: file_name(path),
            version: None,
            date: None,
            sha256: sha(path)?,
            url: "https://tatoeba.org/en/downloads".into(),
            license: "CC BY 2.0 FR".into(),
        });
    }

    // Characters.
    step("reading KANJIDIC2, KRADFILE and animCJK", log);
    let kd: KanjidicFile = serde_json::from_reader(BufReader::new(File::open(&sources.kanjidic)?))
        .map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {e}", sources.kanjidic.display()),
            )
        })?;
    infos.push(SourceInfo {
        name: "KANJIDIC2 (English), via jmdict-simplified".into(),
        file: file_name(&sources.kanjidic),
        version: Some(format!(
            "jmdict-simplified {}; database {}",
            kd.version, kd.database_version
        )),
        date: Some(kd.dict_date.clone()).filter(|d| !d.is_empty()),
        sha256: sha(&sources.kanjidic)?,
        url: "https://github.com/scriptin/jmdict-simplified".into(),
        license: "CC BY-SA 4.0 (EDRDG licence)".into(),
    });
    let krad: KradFile = serde_json::from_reader(BufReader::new(File::open(&sources.kradfile)?))
        .map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {e}", sources.kradfile.display()),
            )
        })?;
    infos.push(SourceInfo {
        name: "KRADFILE, via jmdict-simplified".into(),
        file: file_name(&sources.kradfile),
        version: Some(format!("jmdict-simplified {}", krad.version)),
        date: None,
        sha256: sha(&sources.kradfile)?,
        url: "https://github.com/scriptin/jmdict-simplified".into(),
        license: "CC BY-SA 4.0 (EDRDG licence)".into(),
    });
    let mut strokes = svg_strokes(&sources.anim_cjk)?;
    let (svg_sha, svg_count) = sha256_svg_dir(&sources.anim_cjk)?;
    infos.push(SourceInfo {
        name: format!("animCJK svgsJa ({svg_count} kanji, components and strokes)"),
        file: "animCJK/svgsJa".into(),
        version: sources
            .anim_cjk_readme
            .as_deref()
            .and_then(anim_cjk_date)
            .map(|d| format!("changelog {d}")),
        date: None,
        sha256: svg_sha,
        url: "https://github.com/parsimonhi/animCJK".into(),
        license: "Arphic Public License (kanji SVGs)".into(),
    });
    if let Some(dir) = &sources.kana_svgs {
        let kana = svg_strokes(dir)?;
        let (kana_sha, kana_count) = sha256_svg_dir(dir)?;
        infos.push(SourceInfo {
            name: format!("animCJK svgsJaKana ({kana_count} kana)"),
            file: "animCJK/svgsJaKana".into(),
            version: sources.kana_version.clone(),
            date: None,
            sha256: kana_sha,
            url: "https://github.com/parsimonhi/animCJK".into(),
            license: "LGPL-3.0-or-later".into(),
        });
        for (cp, s) in kana {
            strokes.entry(cp).or_insert(s);
        }
    }
    let mut characters: BTreeMap<u32, Character> = BTreeMap::new();
    for c in kd.characters {
        let Some(ch) = c.literal.chars().next() else {
            continue;
        };
        let mut on = Vec::new();
        let mut kun = Vec::new();
        let mut meanings = Vec::new();
        let mut nanori = Vec::new();
        if let Some(rm) = c.reading_meaning {
            for g in rm.groups {
                for r in g.readings {
                    match r.kind.as_str() {
                        "ja_on" => on.push(r.value),
                        "ja_kun" => kun.push(r.value),
                        _ => {}
                    }
                }
                meanings.extend(
                    g.meanings
                        .into_iter()
                        .filter(|m| m.lang == "en")
                        .map(|m| m.value),
                );
            }
            nanori = rm.nanori;
        }
        let radical = c
            .radicals
            .iter()
            .find(|r| r.kind == "classical")
            .and_then(|r| u8::try_from(r.value).ok());
        characters.insert(
            ch as u32,
            Character {
                literal: c.literal.clone(),
                meanings,
                on,
                kun,
                nanori,
                stroke_count: c.misc.stroke_counts.first().copied(),
                grade: c.misc.grade,
                jlpt: c.misc.jlpt_level,
                frequency: c.misc.frequency,
                radical,
                components: krad.kanji.get(&c.literal).cloned().unwrap_or_default(),
                strokes: Vec::new(),
            },
        );
    }
    for (cp, s) in strokes {
        let ch = characters.entry(cp).or_insert_with(|| Character {
            literal: char::from_u32(cp).map(String::from).unwrap_or_default(),
            ..Default::default()
        });
        if ch.stroke_count.is_none() {
            ch.stroke_count = u8::try_from(s.len()).ok();
        }
        ch.strokes = s;
    }
    for (lit, comps) in &krad.kanji {
        if let Some(ch) = lit.chars().next() {
            characters.entry(ch as u32).or_insert_with(|| Character {
                literal: lit.clone(),
                components: comps.clone(),
                ..Default::default()
            });
        }
    }

    // Search keys: every form, folded.
    step("indexing forms", log);
    let mut keys: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for (i, w) in words.iter().enumerate() {
        let mut own = HashSet::new();
        for f in w
            .kanji
            .iter()
            .map(|k| &k.text)
            .chain(w.kana.iter().map(|k| &k.text))
        {
            let key = crate::kana::fold(f);
            if own.insert(key.clone()) {
                keys.entry(key).or_default().push(i as u32);
            }
        }
    }

    step("writing", log);
    let mut writer = Writer::new();
    let ids: Vec<u32> = words
        .iter()
        .map(|w| w.id.parse::<u32>().unwrap_or(u32::MAX))
        .collect();
    let key_list: Vec<&str> = keys.keys().map(|k| k.as_str()).collect();
    let (key_blob, key_offsets) = format::string_table(&key_list);
    let mut posting_offsets = vec![0u32];
    let mut postings = Vec::new();
    for v in keys.values() {
        postings.extend_from_slice(v);
        posting_offsets.push(postings.len() as u32);
    }
    let (entry_data, entry_offsets) = format::chunked(&words, ENTRIES_PER_CHUNK);
    let cps: Vec<u32> = characters.keys().copied().collect();
    let chars: Vec<Character> = characters.into_values().collect();
    let (char_data, char_offsets) = format::chunked(&chars, CHARACTERS_PER_CHUNK);
    let (pool_data, pool_offsets) = format::chunked(&pool, EXAMPLES_PER_CHUNK);

    let counts = Counts {
        entries: words.len() as u32,
        keys: key_list.len() as u32,
        entries_with_pitch: pitched,
        entries_with_frequency: words.iter().filter(|w| w.frequency_rank.is_some()).count() as u32,
        sense_examples: sense_examples as u32,
        pool_examples: pool.len() as u32,
        characters: chars.len() as u32,
        characters_with_strokes: chars.iter().filter(|c| !c.strokes.is_empty()).count() as u32,
        kanjidic_characters: chars
            .iter()
            .filter(|c| !c.meanings.is_empty() || !c.on.is_empty() || !c.kun.is_empty())
            .count() as u32,
    };
    let meta = Meta {
        format: format::FORMAT_VERSION,
        built: today(),
        builder: format!("pack_japanese {}", env!("CARGO_PKG_VERSION")),
        sources: infos,
        counts,
        pitch: pitch_report,
    };
    writer.raw("meta", serde_json::to_vec(&meta).expect("meta serializes"));
    writer.raw("wids", format::u32s(&ids));
    writer.raw("wkeys", key_blob);
    writer.raw("wkoff", format::u32s(&key_offsets));
    writer.raw("wpoff", format::u32s(&posting_offsets));
    writer.raw("wpost", format::u32s(&postings));
    writer.raw("wchunks", format::u64s(&entry_offsets));
    writer.raw("wdata", entry_data);
    writer.raw("ccps", format::u32s(&cps));
    writer.raw("cchunks", format::u64s(&char_offsets));
    writer.raw("cdata", char_data);
    writer.raw("xchunks", format::u64s(&pool_offsets));
    writer.raw("xdata", pool_data);
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    // Written beside the target and renamed, so an open pack is never half written.
    let tmp = out.with_extension("pack.partial");
    let bytes = {
        let mut file = BufWriter::new(File::create(&tmp)?);
        let n = writer.write(&mut file)?;
        file.flush()?;
        n
    };
    fs::rename(&tmp, out)?;
    step("done", log);
    Ok(Report {
        meta,
        bytes,
        seconds: started.elapsed().as_secs_f64(),
    })
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_and_stroke_numbers_parse() {
        assert_eq!(
            parse_median("M454 53L492 97L359 308"),
            vec![[454, 53], [492, 97], [359, 308]]
        );
        assert_eq!(
            parse_median("M-170 442L-210 484"),
            vec![[-170, 442], [-210, 484]]
        );
        assert_eq!(
            parse_median("M10 20H30V40"),
            vec![[10, 20], [30, 20], [30, 40]]
        );
        assert_eq!(stroke_number("z39135d3a", 'd'), Some((3, "a".into())));
        assert_eq!(stroke_number("z39135c12", 'c'), Some((12, "".into())));
        assert_eq!(stroke_number("z39135c12", 'd'), None);
    }
}
