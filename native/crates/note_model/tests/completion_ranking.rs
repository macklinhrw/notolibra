//! Port of tests/completion-ranking.test.ts.

use std::collections::{HashMap, HashSet};

use note_model::completion::{CompletionRanking, match_wiki_files, wiki_files};
use note_model::tags::{TagOption, match_tags};

const PATHS: [&str; 5] = [
    "Rank.md",
    "Rank oldest.md",
    "Rank newest.md",
    "Rank middle.md",
    "Other Rank.md",
];

fn ranking() -> CompletionRanking {
    CompletionRanking {
        open: HashSet::from(["Rank oldest.md".to_string(), "Other Rank.md".to_string()]),
        created: HashMap::from([
            ("Rank.md".to_string(), 1.0),
            ("Rank oldest.md".to_string(), 2.0),
            ("Rank middle.md".to_string(), 3.0),
            ("Rank newest.md".to_string(), 4.0),
        ]).into(),
    }
}

fn tags() -> Vec<TagOption> {
    PATHS
        .iter()
        .map(|path| TagOption {
            path: Some(path.to_string()),
            name: path.replace(".md", ""),
            count: if *path == "Rank middle.md" { 100 } else { 0 },
            ..Default::default()
        })
        .collect()
}

#[test]
fn keeps_text_relevance_ahead_of_open_status_and_creation_time_for_both_syntaxes() {
    let ranking = ranking();
    let expected = [
        "Rank.md",
        "Rank oldest.md",
        "Rank newest.md",
        "Rank middle.md",
        "Other Rank.md",
    ];
    let files = wiki_files(&PATHS);
    let wiki: Vec<&str> = match_wiki_files(&files, "Rank", Some(&ranking))
        .iter()
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(wiki, expected);
    let tags = tags();
    let tagged: Vec<&str> = match_tags(&tags, "Rank", &[], Some(&ranking))
        .iter()
        .map(|t| t.path.as_deref().unwrap())
        .collect();
    assert_eq!(tagged, expected);
}

#[test]
fn ranks_empty_queries_by_open_notes_and_then_newest_creation_without_mutating_catalogs() {
    let ranking = ranking();
    let files = wiki_files(&PATHS);
    let original = files.clone();
    let paths: Vec<&str> = match_wiki_files(&files, "", Some(&ranking))
        .iter()
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(
        paths,
        [
            "Rank oldest.md",
            "Other Rank.md",
            "Rank newest.md",
            "Rank middle.md",
            "Rank.md"
        ]
    );
    assert_eq!(files, original);
}

#[test]
fn uses_the_latest_open_set_excludes_nonmatches_and_preserves_tag_exclusion_and_aliases() {
    let ranking = ranking();
    let closed = CompletionRanking {
        open: HashSet::new(),
        ..ranking.clone()
    };
    let files = wiki_files(&PATHS);
    assert_eq!(
        match_wiki_files(&files, "Rank ", Some(&closed))[1].path,
        "Rank newest.md"
    );
    assert!(match_wiki_files(&files, "nonmatching", Some(&ranking)).is_empty());
    let tags = tags();
    assert_eq!(
        match_tags(&tags, "Rank", &["Rank"], Some(&ranking))[0]
            .path
            .as_deref(),
        Some("Rank oldest.md")
    );
    let alias = [TagOption {
        name: "Alias target".to_string(),
        path: Some("Rank newest.md".to_string()),
        aliases: vec!["alternate".to_string()],
        count: 0,
        ..Default::default()
    }];
    assert_eq!(
        match_tags(&alias, "alternate", &[], Some(&ranking)).len(),
        1
    );
}

#[test]
fn sorts_missing_invalid_creation_dates_last_with_deterministic_ties() {
    let context = CompletionRanking {
        open: HashSet::new(),
        created: HashMap::from([
            ("B.md".to_string(), f64::NAN),
            ("C.md".to_string(), f64::INFINITY),
            ("D.md".to_string(), 5.0),
        ]).into(),
    };
    let files = wiki_files(&["C.md", "B.md", "A.md", "D.md"]);
    let paths: Vec<&str> = match_wiki_files(&files, "", Some(&context))
        .iter()
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(paths, ["D.md", "A.md", "B.md", "C.md"]);
}
