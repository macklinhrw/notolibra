//! Port of tests/wiki-completion.test.ts.

use note_model::completion::{match_wiki_files, wiki_files, wiki_query};

#[test]
fn finds_partial_targets_and_preserves_closing_brackets_headings_and_aliases() {
    let q = wiki_query("A [[Les", 7).unwrap();
    assert_eq!(
        (q.from, q.query.as_str(), q.suffix.as_str(), q.end),
        (4, "Les", "]]", 7)
    );
    let q = wiki_query("[[Les]]", 5).unwrap();
    assert_eq!((q.from, q.to, q.suffix.as_str(), q.end), (2, 5, "]]", 7));
    let q = wiki_query("[[Lesson#Heading|Alias]]", 5).unwrap();
    assert_eq!(
        (q.to, q.suffix.as_str(), q.end),
        (8, "#Heading|Alias]]", 24)
    );
    for text in [
        "\\[[Les",
        "[[Lesson|Alias",
        "[[Lesson#Heading",
        "[[done]]",
        "[[bad\ntext",
    ] {
        assert_eq!(wiki_query(text, text.len()), None, "{text:?}");
    }
    assert_eq!(
        wiki_query("![[Pic", 6).map(|q| q.query).as_deref(),
        Some("Pic")
    );
}

#[test]
fn matches_names_and_paths_ranks_exact_names_first_and_disambiguates_duplicates() {
    let files = wiki_files(&[
        "Other/Lesson.md",
        "Course/Lesson.md",
        "Notes/Lesson plan.md",
        "日本語.md",
        "assets/Picture.png",
    ]);
    let names: Vec<&str> = match_wiki_files(&files, "Lesson", None)
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(names, ["Lesson", "Lesson", "Lesson plan"]);
    assert_eq!(
        match_wiki_files(&files, "course lesson", None)[0].target,
        "/Course/Lesson"
    );
    assert_eq!(match_wiki_files(&files, "日本", None)[0].target, "日本語");
    assert_eq!(
        match_wiki_files(&files, "picture", None)[0].target,
        "Picture.png"
    );
    assert!(match_wiki_files(&files, "absent", None).is_empty());
    assert_eq!(wiki_files(&["A#B.md"])[0].target, "A%23B");
}
