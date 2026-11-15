//! Compares `note_references`, `merge_mention_previews`, `preview_runs`,
//! `knowledge_text` and `unlinked_mentions` with the Electron app's
//! `noteReferences`, `mergeMentionPreviews`, `MentionPreview` and
//! `SearchIndex.unlinked` on `tests/golden/mentions.json.zst` (written by
//! archive/electron/scripts/native-editor/mentions.golden.test.ts), and reports the
//! agreement per corpus. `MENTIONS_GOLDEN=<file>` reads another golden
//! (a real vault's, kept outside the repository).

use std::collections::BTreeMap;

use note_model::frontmatter::{PropertyValue, inspect_frontmatter};
use note_model::mentions::preview_runs;
use note_model::references::{MentionExcerpt, knowledge_text, merge_mention_previews, note_references};
use note_model::unlinked::{ProseBlock, ProseNote, prose_blocks, unlinked_mentions};
use serde_json::{Value, json};

fn utf16(text: &str) -> i64 {
    text.chars().map(|c| c.len_utf16() as i64).sum()
}

/// The TypeScript's `previewOffset`, from the excerpt's byte offsets into
/// `base` (the note, or the property value it came from).
fn preview_offset(base: &str, mention: &MentionExcerpt) -> i64 {
    let start = mention.preview_start.min(base.len());
    let start = (0..=start).rev().find(|&i| base.is_char_boundary(i)).unwrap_or(0);
    utf16(&base[..start]) - if mention.preview_lead > 0 { 1 } else { 0 }
}

fn property_value(text: &str, scope: &str) -> Option<String> {
    let (name, index) = scope.rsplit_once(':')?;
    let index: usize = index.parse().ok()?;
    let header = inspect_frontmatter(text);
    let property = header.properties().iter().find(|p| p.name == name)?;
    match &property.value {
        PropertyValue::List(items) => items.get(index).cloned(),
        PropertyValue::Text(value) if index == 0 => Some(value.clone()),
        _ => None,
    }
}

fn excerpt_json(text: &str, mention: &MentionExcerpt) -> Value {
    let base = mention.preview_scope.as_deref().and_then(|scope| property_value(text, scope));
    let offset = if mention.context == ["Properties"] { 0 } else { preview_offset(base.as_deref().unwrap_or(text), mention) };
    json!({
        "from": mention.from, "to": mention.to, "blockFrom": mention.block_from, "context": mention.context,
        "snippet": mention.snippet, "preview": mention.preview,
        "highlights": mention.highlights.iter().map(|r| json!([r.from, r.to])).collect::<Vec<_>>(),
        "previewOffset": offset, "previewScope": mention.preview_scope,
    })
}

fn runs_json(mention: &MentionExcerpt) -> Value {
    let runs = preview_runs(&mention.preview, &mention.highlights);
    Value::Array(
        runs.into_iter()
            .map(|run| {
                let mut style: Vec<&str> = Vec::new();
                for (on, name) in
                    [(run.code, "code"), (run.del, "del"), (run.em, "em"), (run.link, "link"), (run.mark, "mark"), (run.strong, "strong")]
                {
                    if on {
                        style.push(name);
                    }
                }
                json!({ "text": run.text, "style": style.join(" ") })
            })
            .collect(),
    )
}

/// Agreement counts per corpus: (agree, total).
#[derive(Default)]
struct Tally(BTreeMap<String, (usize, usize)>);

impl Tally {
    fn add(&mut self, corpus: &str, ok: bool) {
        let entry = self.0.entry(corpus.to_owned()).or_default();
        entry.0 += ok as usize;
        entry.1 += 1;
    }
    fn total(&self) -> (usize, usize) {
        self.0.values().fold((0, 0), |(a, t), (x, y)| (a + x, t + y))
    }
    fn report(&self, what: &str) -> f64 {
        let (agree, total) = self.total();
        let rate = if total == 0 { 1. } else { agree as f64 / total as f64 };
        let rows: Vec<String> = self.0.iter().map(|(corpus, (a, t))| format!("{corpus} {a}/{t}")).collect();
        eprintln!("{what}: {agree}/{total} ({:.2}%) — {}", rate * 100., rows.join(", "));
        rate
    }
}

/// Merges adjacent runs with the same style (the TypeScript's runs come
/// from HTML, where nesting splits them differently).
fn normalize(runs: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for run in runs.as_array().unwrap() {
        let (text, style) = (run["text"].as_str().unwrap(), run["style"].as_str().unwrap());
        match out.last_mut() {
            Some(last) if last.1 == style => last.0.push_str(text),
            _ => out.push((text.to_owned(), style.to_owned())),
        }
    }
    out
}

#[test]
fn mentions_match_the_typescript() {
    let path = std::env::var("MENTIONS_GOLDEN")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/mentions.json.zst").to_owned());
    let file = std::fs::File::open(&path).expect("golden mentions (run the generator)");
    let decoder = ruzstd::decoding::StreamingDecoder::new(file).expect("zstd golden");
    let golden: Value = serde_json::from_reader(std::io::BufReader::new(decoder)).expect("golden JSON");
    let verbose = std::env::var_os("MENTIONS_VERBOSE").is_some();
    let (mut documents, mut references, mut merged, mut rendered, mut knowledge) = Default::default();
    let (documents, references, merged, rendered, knowledge): (&mut Tally, &mut Tally, &mut Tally, &mut Tally, &mut Tally) =
        (&mut documents, &mut references, &mut merged, &mut rendered, &mut knowledge);
    let mut failures: Vec<String> = Vec::new();
    let mut render_failures: Vec<String> = Vec::new();
    let cases = golden["cases"].as_array().unwrap();
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let corpus = name.split('/').next().unwrap_or(name);
        let text = case["text"].as_str().unwrap();
        if case.get("error").is_some() {
            continue;
        }
        let got = note_references(text);
        let expected = case["refs"].as_array().unwrap();
        let mut same_document = got.len() == expected.len();
        for (index, want) in expected.iter().enumerate() {
            let ok = got.get(index).is_some_and(|reference| {
                let mut value = excerpt_json(text, &reference.excerpt);
                value["target"] = json!(reference.target);
                value == *want
            });
            references.add(corpus, ok);
            if !ok {
                same_document = false;
            }
        }
        documents.add(corpus, same_document);
        if !same_document && failures.len() < 40 {
            let got: Vec<Value> = got
                .iter()
                .map(|reference| {
                    let mut value = excerpt_json(text, &reference.excerpt);
                    value["target"] = json!(reference.target);
                    value
                })
                .collect();
            let first = (0..expected.len().max(got.len())).find(|&i| expected.get(i) != got.get(i)).unwrap_or(0);
            failures.push(format!(
                "{name}: {} expected, {} got; first difference at {first}\n  text {:?}\n  expected {}\n  got      {}",
                expected.len(),
                got.len(),
                if text.len() > 600 { &text[..text.char_indices().nth(600).map_or(text.len(), |(i, _)| i)] } else { text },
                expected.get(first).map_or("none".into(), |v| v.to_string()),
                got.get(first).map_or("none".into(), |v| v.to_string())
            ));
        }
        if same_document {
            let excerpts: Vec<MentionExcerpt> = got.into_iter().map(|r| r.excerpt).collect();
            let mine = merge_mention_previews(&excerpts);
            for (index, want) in case["merged"].as_array().unwrap().iter().enumerate() {
                let Some(mention) = mine.get(index) else {
                    merged.add(corpus, false);
                    continue;
                };
                let value = excerpt_json(text, mention);
                let ok = value["blockFrom"] == want["blockFrom"] && value["highlights"] == want["highlights"];
                merged.add(corpus, ok);
                if !ok && verbose {
                    eprintln!(
                        "merged {name}: {:?}\n  expected {} {}\n  got      {} {}",
                        mention.preview, want["blockFrom"], want["highlights"], value["blockFrom"], value["highlights"]
                    );
                }
                if ok {
                    let (got_runs, want_runs) = (normalize(&runs_json(mention)), normalize(&want["runs"]));
                    let ok = got_runs == want_runs;
                    rendered.add(corpus, ok);
                    if !ok && render_failures.iter().filter(|f: &&String| f.starts_with(corpus)).count() < 8 {
                        render_failures.push(format!(
                            "{name}: {:?} {:?}\n  expected {want_runs:?}\n  got      {got_runs:?}",
                            mention.preview, mention.highlights
                        ));
                    }
                }
            }
        }
        if let Some(want) = case["knowledge"].as_str() {
            knowledge.add(corpus, knowledge_text(text) == want);
        }
    }

    // Unlinked mentions over the golden vault.
    let prefix = golden["notePrefix"].as_str().unwrap_or("vault/");
    let notes: Vec<(String, String, Vec<ProseBlock>)> = cases
        .iter()
        .filter_map(|case| {
            let path = case["name"].as_str()?.strip_prefix(prefix)?.to_owned();
            let title = path.rsplit('/').next().unwrap().rsplit_once('.').map_or(path.as_str(), |(stem, _)| stem).to_owned();
            Some((path.clone(), title, prose_blocks(case["text"].as_str()?)))
        })
        .collect();
    let mut unlinked = Tally::default();
    let mut unlinked_failures = Vec::new();
    for set in golden["unlinked"].as_array().unwrap() {
        for query in set.as_array().unwrap() {
            let target = query["target"].as_str().unwrap();
            let names: Vec<String> = query["names"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_owned()).collect();
            let groups =
                unlinked_mentions(notes.iter().map(|(path, title, blocks)| ProseNote { path, title, blocks }), target, &names, &[]);
            let got: Vec<Value> = groups
                .iter()
                .map(|group| {
                    json!({ "path": group.path, "title": group.title, "mentions": group.mentions.iter().map(|m| json!({
                        "from": m.from, "to": m.to, "blockFrom": m.block_from, "context": m.context, "preview": m.preview,
                        "highlights": m.highlights.iter().map(|r| json!([r.from, r.to])).collect::<Vec<_>>(),
                    })).collect::<Vec<_>>() })
                })
                .collect();
            let want = query["groups"].as_array().unwrap();
            for group in want {
                let ok = got.iter().any(|g| g == group);
                unlinked.add("groups", ok);
                if !ok && unlinked_failures.len() < 10 {
                    let mine = got.iter().find(|g| g["path"] == group["path"]);
                    unlinked_failures.push(format!(
                        "{target} {names:?}:\n  expected {group}\n  got      {}",
                        mine.map_or("none".into(), |g| g.to_string())
                    ));
                }
            }
            for group in &got {
                if !want.iter().any(|g| g["path"] == group["path"]) {
                    unlinked.add("extra", false);
                    if unlinked_failures.len() < 10 {
                        unlinked_failures.push(format!("{target} {names:?}: unexpected {group}"));
                    }
                }
            }
        }
    }

    let documents_rate = documents.report("documents with identical references");
    let references_rate = references.report("references");
    let merged_rate = merged.report("merged rows");
    let rendered_rate = rendered.report("rendered previews");
    let knowledge_rate = knowledge.report("knowledge text");
    let unlinked_rate = unlinked.report("unlinked groups");
    if verbose {
        for failure in failures.iter().chain(&render_failures).chain(&unlinked_failures) {
            eprintln!("{failure}\n");
        }
    }
    // The floors are the measured agreement (docs/native-editor.md); a
    // regression below them fails.
    let floor = |rate: f64, min: f64, what: &str, examples: &[String]| {
        assert!(
            rate >= min,
            "{what}: {:.3}% < {:.3}%\n{}",
            rate * 100.,
            min * 100.,
            examples.iter().take(5).cloned().collect::<Vec<_>>().join("\n")
        );
    };
    // Measured October 17, 2026: documents 99.78%, references 99.55%,
    // merged rows 99.98%, rendered previews 99.16%, knowledge text and
    // unlinked groups 100% (on a real 3,839-note vault: references and
    // unlinked groups 100%, merged rows and previews all but one each). The rest are fuzz and spec edge cases where
    // Lezer's tokenizing differs from micromark's, cuts inside a surrogate
    // pair (the TypeScript leaves a lone surrogate), and remark-gfm tables.
    if std::env::var_os("MENTIONS_GOLDEN").is_none() {
        floor(documents_rate, 0.997, "documents", &failures);
        floor(references_rate, 0.995, "references", &failures);
        floor(merged_rate, 0.999, "merged rows", &failures);
        floor(rendered_rate, 0.99, "rendered previews", &render_failures);
        floor(knowledge_rate, 1.0, "knowledge text", &failures);
        floor(unlinked_rate, 1.0, "unlinked", &unlinked_failures);
    }
}
