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

#[test]
fn finds_names_through_typos_and_close_letters_after_the_literal_matches() {
    let files = wiki_files(&[
        "Food/Kefir.md",
        "Food/Kefir grains.md",
        "Tech/Ergonomic keyboard.md",
        "Podcasts/A long talk about recursion, sorting and other topics in programming.md",
        "Ideas/Recursion.md",
    ]);
    let names = |query: &str| -> Vec<String> { match_wiki_files(&files, query, None).iter().map(|f| f.name.clone()).collect() };
    // One letter wrong, swapped or missing.
    assert_eq!(names("kefri"), ["Kefir", "Kefir grains"]);
    assert_eq!(names("ergonmic"), ["Ergonomic keyboard"]);
    assert_eq!(names("keybaord ergonomic"), ["Ergonomic keyboard"]);
    // The exact name first, then other literal matches, then loose ones.
    assert_eq!(names("recursion"), ["Recursion", "A long talk about recursion, sorting and other topics in programming"]);
    assert_eq!(names("kefir gra"), ["Kefir grains"]);
    let tiers: Vec<u8> = note_model::completion::rank_wiki_files(&files, "recurson", None).iter().map(|(_, tier)| *tier).collect();
    assert_eq!(tiers, [3, 3]);
    // Letters close together: an abbreviation; scattered letters don't match.
    assert_eq!(names("kfr"), ["Kefir", "Kefir grains"]);
    assert!(names("kzx").is_empty());
    assert!(names("absent").is_empty());
}

/// `WIKI_FILES=<file of paths> cargo test -p note_model --release --test wiki_completion -- --ignored --nocapture`.
#[test]
#[ignore]
fn timing_on_a_real_catalog() {
    let paths: Vec<String> = std::fs::read_to_string(std::env::var("WIKI_FILES").unwrap()).unwrap().lines().map(str::to_owned).collect();
    let files = wiki_files(&paths);
    for query in ["k", "ke", "kef", "kefri", "ergonmic keybaord", "zzzz"] {
        let started = std::time::Instant::now();
        let found = match_wiki_files(&files, query, None).len();
        println!("{query:?}: {found} of {} in {:.2} ms", files.len(), started.elapsed().as_secs_f64() * 1e3);
    }
}
