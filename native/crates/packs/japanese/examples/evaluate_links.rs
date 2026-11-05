//! Runs the linker over vocabulary lists (CSV) and reports sure, uncertain
//! and unmatched counts, sampled sure links, and agreement with remlang's
//! TOBIRA links where the rows overlap. It prints to the terminal only; the
//! lists may be personal and nothing of them is written anywhere.
//!
//! ```sh
//! cargo run --release -p pack_japanese --example evaluate_links -- [--pack <file>]
//!     [--remlang <decklists dir with tobira-1, tobira-2>] [--samples 20] <list.csv>...
//! ```
//!
//! Columns are found by name: the word from `word`, else `kanji`, else
//! `reading`; the reading from `reading`; the gloss from `english`,
//! `meaning` or `gloss`; the part of speech from `pos`, `verb_type` or
//! `part_of_speech`.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::Instant;

use pack_japanese::link::word_variants;
use pack_japanese::{Decision, ListRow, Pack, fold};

/// CSV records (quoted fields may hold commas, quotes and line breaks).
fn read_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => row.push(std::mem::take(&mut field)),
            '\n' if !quoted => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            '\r' if !quoted => {}
            c => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

struct RemlangRow {
    word: String,
    kana: String,
    english: String,
    tag: String,
    entry: Option<String>,
    senses: BTreeSet<usize>,
    all_senses: bool,
}

fn load_remlang(dir: &std::path::Path) -> Vec<RemlangRow> {
    let mut out = Vec::new();
    for book in ["tobira-1", "tobira-2"] {
        let Ok(files) = std::fs::read_dir(dir.join(book)) else {
            continue;
        };
        for f in files.flatten() {
            let Ok(text) = std::fs::read_to_string(f.path()) else {
                continue;
            };
            let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
                continue;
            };
            for r in json["list"].as_array().into_iter().flatten() {
                let s = |k: &str| r[k].as_str().unwrap_or("").to_string();
                let link = &r["dictionaryLink"];
                let entry = link["entryId"]
                    .as_str()
                    .map(|e| e.trim_start_matches("ja:jmdict:").to_string());
                let senses = link["senseIds"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s.as_str()?.rsplit(':').next()?.parse().ok())
                    .collect();
                out.push(RemlangRow {
                    word: if s("kanji").is_empty() {
                        s("kana")
                    } else {
                        s("kanji")
                    },
                    kana: s("kana"),
                    english: s("english"),
                    tag: s("sourceTag"),
                    entry,
                    senses,
                    all_senses: link["usesAllSenses"].as_bool().unwrap_or(false),
                });
            }
        }
    }
    out
}

#[derive(Default)]
struct Agreement {
    overlap: usize,
    both_linked: usize,
    same_entry: usize,
    same_senses: usize,
    ours_sure: usize,
    ours_sure_same_entry: usize,
    ours_sure_same_senses: usize,
    theirs_all_senses: usize,
    /// Both linked, remlang to specific senses.
    specific: usize,
    specific_same_senses: usize,
}

impl Agreement {
    fn add(&mut self, ours: &Decision, theirs: &RemlangRow) {
        self.overlap += 1;
        if theirs.all_senses {
            self.theirs_all_senses += 1;
        }
        let (id, senses, sure) = match ours {
            Decision::Sure { id, senses, .. } => (
                Some(id.clone()),
                senses.iter().copied().collect::<BTreeSet<_>>(),
                true,
            ),
            Decision::Uncertain { candidates, .. } => (
                candidates.first().map(|c| c.id.clone()),
                candidates
                    .first()
                    .map(|c| c.matched.iter().copied().collect())
                    .unwrap_or_default(),
                false,
            ),
            Decision::NoMatch => (None, BTreeSet::new(), false),
        };
        let Some(their_id) = &theirs.entry else {
            return;
        };
        let Some(id) = id else { return };
        self.both_linked += 1;
        if *their_id == id {
            self.same_entry += 1;
            if senses == theirs.senses {
                self.same_senses += 1;
            }
        }
        if !theirs.all_senses {
            self.specific += 1;
            if *their_id == id && senses == theirs.senses {
                self.specific_same_senses += 1;
            }
        }
        if sure {
            self.ours_sure += 1;
            if *their_id == id {
                self.ours_sure_same_entry += 1;
                if senses == theirs.senses {
                    self.ours_sure_same_senses += 1;
                }
            }
        }
    }

    fn print(&self, label: &str) {
        let pct = |a: usize, b: usize| {
            if b == 0 {
                0.0
            } else {
                100.0 * a as f64 / b as f64
            }
        };
        println!(
            "  remlang agreement ({label}): {} rows overlap ({} linked by remlang to all senses)",
            self.overlap, self.theirs_all_senses
        );
        println!(
            "    both linked {}: same entry {} ({:.1}%), same senses {} ({:.1}%)",
            self.both_linked,
            self.same_entry,
            pct(self.same_entry, self.both_linked),
            self.same_senses,
            pct(self.same_senses, self.both_linked)
        );
        println!(
            "    where remlang named senses {}: same entry and senses {} ({:.1}%)",
            self.specific,
            self.specific_same_senses,
            pct(self.specific_same_senses, self.specific)
        );
        println!(
            "    our sure links with a remlang link {}: same entry {} ({:.1}%), same senses {} ({:.1}%)",
            self.ours_sure,
            self.ours_sure_same_entry,
            pct(self.ours_sure_same_entry, self.ours_sure),
            self.ours_sure_same_senses,
            pct(self.ours_sure_same_senses, self.ours_sure)
        );
    }
}

fn describe(pack: &Pack, row: &ListRow, d: &Decision) -> String {
    match d {
        Decision::Sure {
            id,
            senses,
            candidate,
        } => {
            let e = pack.entry(id);
            let glosses: Vec<String> = senses
                .iter()
                .map(|&s| {
                    format!(
                        "[{s}] {}",
                        e.as_ref()
                            .and_then(|e| e.sense.get(s))
                            .map(|s| s.gloss_text())
                            .unwrap_or_default()
                    )
                })
                .collect();
            format!(
                "{} {} \"{}\" → {} {}【{}】 {} (confidence {:.2})",
                row.word,
                row.reading.as_deref().unwrap_or(""),
                row.gloss.as_deref().unwrap_or(""),
                id,
                candidate.form,
                candidate.reading,
                glosses.join(" "),
                candidate.confidence
            )
        }
        other => format!("{other:?}"),
    }
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut take = |flag: &str| -> Option<String> {
        let i = args.iter().position(|a| a == flag)?;
        let v = args.get(i + 1).cloned();
        args.drain(i..(i + 2).min(args.len()));
        v
    };
    let pack_path = take("--pack")
        .map(PathBuf::from)
        .unwrap_or_else(pack_japanese::default_path);
    let remlang = take("--remlang").map(PathBuf::from);
    let samples: usize = take("--samples").and_then(|s| s.parse().ok()).unwrap_or(20);
    let show: usize = take("--show").and_then(|s| s.parse().ok()).unwrap_or(0);
    let disagreements: usize = take("--disagreements")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let pack = Pack::open(&pack_path).unwrap_or_else(|e| {
        eprintln!("{}: {e}", pack_path.display());
        std::process::exit(1);
    });
    let theirs = remlang.as_deref().map(load_remlang).unwrap_or_default();
    // (folded word, folded kana) → remlang row
    let mut by_key: HashMap<(String, String), usize> = HashMap::new();
    for (i, r) in theirs.iter().enumerate() {
        for (v, _) in word_variants(&r.word) {
            by_key.entry((fold(&v), fold(&r.kana))).or_insert(i);
        }
    }

    let mut all_sure = Vec::new();
    for path in &args {
        let Ok(text) = std::fs::read_to_string(path) else {
            eprintln!("can't read {path}");
            continue;
        };
        let rows = read_csv(&text);
        let Some(header) = rows.first() else { continue };
        let col = |names: &[&str]| {
            names
                .iter()
                .find_map(|n| header.iter().position(|h| h.trim() == *n))
        };
        let (word_c, kanji_c, reading_c, gloss_c, pos_c) = (
            col(&["word"]),
            col(&["kanji"]),
            col(&["reading"]),
            col(&["english", "meaning", "meanings", "gloss"]),
            col(&["pos", "verb_type", "part_of_speech"]),
        );
        let name = std::path::Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let get = |r: &Vec<String>, c: Option<usize>| {
            c.and_then(|c| r.get(c))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let (mut sure, mut uncertain, mut none) = (0, 0, 0);
        let mut reasons: std::collections::BTreeMap<String, usize> = Default::default();
        let mut agreement = Agreement::default();
        let started = Instant::now();
        let mut count = 0;
        for r in rows.iter().skip(1) {
            let word = get(r, word_c)
                .or_else(|| get(r, kanji_c))
                .or_else(|| get(r, reading_c));
            let Some(word) = word else { continue };
            count += 1;
            let row = ListRow {
                word,
                reading: get(r, reading_c),
                gloss: get(r, gloss_c),
                part_of_speech: get(r, pos_c),
            };
            let d = pack.link(&row);
            match &d {
                Decision::Sure { .. } => {
                    sure += 1;
                    all_sure.push((name.clone(), row.clone(), d.clone()));
                }
                Decision::Uncertain { candidates, reason } => {
                    *reasons.entry(format!("{reason:?}")).or_default() += 1;
                    if uncertain < show {
                        let c: Vec<String> = candidates
                            .iter()
                            .take(3)
                            .map(|c| {
                                format!("{} {} {:?} {:.2}", c.id, c.form, c.matched, c.confidence)
                            })
                            .collect();
                        println!(
                            "  uncertain ({reason:?}): {} {} \"{}\" {} → {}",
                            row.word,
                            row.reading.as_deref().unwrap_or(""),
                            row.gloss.as_deref().unwrap_or(""),
                            row.part_of_speech.as_deref().unwrap_or(""),
                            c.join(" | ")
                        );
                    }
                    uncertain += 1
                }
                Decision::NoMatch => {
                    if none < show {
                        println!(
                            "  no match: {} {} \"{}\"",
                            row.word,
                            row.reading.as_deref().unwrap_or(""),
                            row.gloss.as_deref().unwrap_or("")
                        );
                    }
                    none += 1
                }
            }
            if !theirs.is_empty() {
                let reading = row.reading.clone().unwrap_or_else(|| row.word.clone());
                let hit = word_variants(&row.word)
                    .into_iter()
                    .flat_map(|(v, _)| {
                        word_variants(&reading)
                            .into_iter()
                            .map(move |(rv, _)| (fold(&v), fold(&rv)))
                    })
                    .find_map(|k| by_key.get(&k).copied());
                if let Some(i) = hit {
                    agreement.add(&d, &theirs[i]);
                }
            }
        }
        let ms = started.elapsed().as_secs_f64() * 1e3;
        println!(
            "{name}: {count} rows: sure {sure} ({:.1}%), uncertain {uncertain} {reasons:?}, no match {none}; {:.2} ms a row",
            100.0 * sure as f64 / count.max(1) as f64,
            ms / count.max(1) as f64
        );
        if !theirs.is_empty() && agreement.overlap > 0 {
            agreement.print("rows joined by word and reading");
        }
    }

    if !theirs.is_empty() {
        // The linker over remlang's own rows (its glosses and headings).
        let mut agreement = Agreement::default();
        let (mut sure, mut uncertain, mut none) = (0, 0, 0);
        let mut shown = 0;
        for r in &theirs {
            let row = ListRow {
                word: r.word.clone(),
                reading: Some(r.kana.clone()),
                gloss: Some(r.english.clone()).filter(|s| !s.is_empty()),
                part_of_speech: Some(r.tag.clone()).filter(|s| !s.is_empty()),
            };
            let d = pack.link(&row);
            match &d {
                Decision::Sure { .. } => sure += 1,
                Decision::Uncertain { .. } => uncertain += 1,
                Decision::NoMatch => none += 1,
            }
            if let (Decision::Sure { id, senses, .. }, Some(their)) = (&d, &r.entry) {
                let ours: BTreeSet<usize> = senses.iter().copied().collect();
                if shown < disagreements && !r.all_senses && (id != their || ours != r.senses) {
                    shown += 1;
                    println!(
                        "  differs: {} | remlang {} {:?}{}",
                        describe(&pack, &row, &d),
                        their,
                        r.senses,
                        if r.all_senses { " (all senses)" } else { "" }
                    );
                }
            }
            agreement.add(&d, r);
        }
        println!(
            "remlang's TOBIRA rows ({}): sure {sure}, uncertain {uncertain}, no match {none}",
            theirs.len()
        );
        agreement.print("remlang's own rows");
    }

    if samples > 0 && !all_sure.is_empty() {
        println!("\n{samples} sampled sure links:");
        let step = (all_sure.len() / samples).max(1);
        for (name, row, d) in all_sure.iter().step_by(step).take(samples) {
            println!("  [{name}] {}", describe(&pack, row, d));
        }
    }
}
