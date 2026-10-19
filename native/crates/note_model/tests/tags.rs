//! Port of tests/tags.test.ts.
//!
//! The second case calls `extractTags`, which also reads `tags:` from YAML
//! frontmatter. This crate doesn't parse YAML, so that case checks the
//! prose half through `inline_tags` (the tags `extractTags` adds after the
//! frontmatter ones, before de-duplication). Skipped assertion: the
//! frontmatter values `notes`, `notes/learning`, `"#日本語"` and the
//! `tags: []` case.

use markdown::parse;
use note_model::tags::{
    TagOption, TagQuery, clean_tag, inline_tags, match_tags, tag_context, tag_query,
};

#[test]
fn recognizes_nested_and_unicode_tags_strips_a_leading_hash_and_rejects_malformed_values() {
    assert_eq!(
        clean_tag(" #notes/日本語 ").as_deref(),
        Some("notes/日本語")
    );
    for value in ["", "a//b", "a/", "a#b", "a[b", "a\nb"] {
        assert_eq!(clean_tag(value), None, "{value:?}");
    }
    assert_eq!(clean_tag("123").as_deref(), Some("123"));
    assert_eq!(clean_tag("has space").as_deref(), Some("has space"));
    assert_eq!(clean_tag("2026/goals").as_deref(), Some("2026/goals"));
    assert_eq!(clean_tag("🚀/日本語").as_deref(), Some("🚀/日本語"));
}

#[test]
fn extracts_unique_metadata_and_prose_tags_without_counting_code_headings_urls_or_link_fragments() {
    let content = "---\ntags: [notes, notes/learning, \"#日本語\"]\n---\n# Heading\n\n#Notes #work/project (#日本語) #123 \\#escaped\n`#code`\n```js\n#fenced\n```\n\n    #indented\n\n[link](https://example.com/#fragment) [[Note#heading]] <https://example.com/#link>\n";
    let names: Vec<String> = inline_tags(content, &parse(content))
        .into_iter()
        .map(|tag| tag.name)
        .collect();
    assert_eq!(names, ["Notes", "work/project", "日本語", "123"]);
    let empty = "---\ntags: []\n---\n# Heading";
    assert!(inline_tags(empty, &parse(empty)).is_empty());
}

#[test]
fn matches_tag_tokens_while_leaving_headings_and_embedded_anchors_alone() {
    let query = |from, to, query: &str| {
        Some(TagQuery {
            from,
            to,
            query: query.to_string(),
        })
    };
    assert_eq!(tag_query("Hello #lear", 11), query(7, 11, "lear"));
    assert_eq!(tag_query("#", 1), query(1, 1, ""));
    assert_eq!(tag_query("#notes/rest", 4), query(1, 11, "not"));
    for text in [
        "##",
        "# Heading",
        "word#tag",
        "\\#tag",
        "file.md#heading",
        "https://example.com/#tag",
    ] {
        assert_eq!(tag_query(text, text.len()), None, "{text:?}");
    }
    let context = |text: &str, at| tag_context(text, at, &parse(text));
    assert!(!context("`#code`", 6));
    assert!(!context("[[Note #fragment]]", 16));
    assert!(!context("---\ntags: []\n---\n", 8));
}

#[test]
fn ranks_prefixes_excludes_already_added_tags_case_insensitively_and_preserves_counts() {
    let tag = |name: &str, count| TagOption {
        name: name.to_string(),
        count,
        ..Default::default()
    };
    let tags = [
        tag("learning", 1),
        tag("notes/learning", 9),
        tag("learn", 3),
    ];
    let names: Vec<&str> = match_tags(&tags, "LEARN", &[], None)
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(names, ["learn", "learning", "notes/learning"]);
    let matched = match_tags(&tags, "#learn", &["LEARN", "#learning"], None);
    assert_eq!(matched, [&tag("notes/learning", 9)]);
}
