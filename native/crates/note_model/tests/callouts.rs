//! Port of the pure-logic cases in tests/callouts.test.tsx ("Obsidian
//! callouts").
//!
//! Skipped DOM rendering assertions (they check `MarkdownView`'s HTML):
//! - "renders a custom title and multiple Markdown paragraphs without
//!   leaking the marker": `data-callout="info"`, `Feedback —
//!   <strong>Context</strong>`, the `brain-note:Reference` link, the
//!   paragraphs' text, and that `[!info]` doesn't leak. Ported as the
//!   header, title and body ranges the renderer would draw.
//! - "supports every standard type…": `data-callout-style` in the HTML
//!   (the `calloutHeader` style half is ported).
//! - "supports default titles…": `>Tip</span>`, the `<details open="">`
//!   count (ported as the default title, fold markers and block count).
//! - "leaves code, escaped markers and normal blockquotes unchanged": the
//!   HTML half (the `calloutModels` half is ported).
//! - "renders lists, tables and links inside the body with the existing
//!   renderer": entirely DOM; not ported.

use markdown::parse;
use note_model::callouts::{
    CalloutFold, CalloutModel, callout_blocks, callout_header, callout_models,
    callout_paragraph_break,
};

fn models(doc: &str) -> Vec<CalloutModel> {
    callout_models(doc, &parse(doc))
}

/// Types `text` at `at` through the `separate` filter, as one input
/// transaction with the caret after the text; returns the new doc and caret.
fn type_text(doc: &str, text: &str, at: usize) -> (String, usize) {
    let tree = parse(doc);
    let mut next = doc.to_string();
    next.insert_str(at, text);
    let mut caret = at + text.len();
    if let Some(pos) = callout_paragraph_break(doc, &tree, &[(at, at, text)]) {
        next.insert(pos, '\n');
        if pos <= caret {
            caret += 1;
        }
    }
    (next, caret)
}

#[test]
fn starts_a_paragraph_of_its_own_when_typing_on_the_empty_line_under_a_callout() {
    let doc = "> [!note] Review\n> - Last point.\n\npost-hint version";
    let gap = doc.find("\n\n").unwrap() + 1;
    let (state, caret) = type_text(doc, "N", gap);
    assert_eq!(
        state,
        "> [!note] Review\n> - Last point.\n\nN\npost-hint version"
    );
    assert_eq!(caret, gap + 2);
    let (state, _) = type_text(&state, "ew", caret);
    assert_eq!(
        state,
        "> [!note] Review\n> - Last point.\n\nNew\npost-hint version"
    );
    assert_eq!(
        models(&state)[0].source(&state),
        "> [!note] Review\n> - Last point."
    );
    // Continuing the callout on purpose, with ">", still works.
    let (quote, _) = type_text(doc, ">", gap);
    assert_eq!(
        quote,
        "> [!note] Review\n> - Last point.\n>\npost-hint version"
    );
}

#[test]
fn renders_a_custom_title_and_multiple_markdown_paragraphs_without_leaking_the_marker() {
    let doc = "> [!info] Feedback — **Context**\n> First paragraph.\n>\n> Second paragraph with [[Reference|a link]].";
    let tree = parse(doc);
    let model = callout_models(doc, &tree)[0];
    let block = &callout_blocks(doc, &tree, model)[0];
    assert_eq!(block.header.kind, "info");
    let (from, to) = block.title.unwrap();
    assert_eq!(&doc[from..to], "Feedback — **Context**");
    let body = &doc[block.body_from.unwrap()..block.to];
    assert!(body.contains("First paragraph.") && body.contains("Second paragraph"));
    assert!(!body.contains("[!info]") && !doc[from..to].contains("[!info]"));
    let link = "> [!info] [[Reference|Title link]]\n> [[Reference]]";
    assert_eq!(models(link).len(), 1);
}

#[test]
fn supports_every_standard_type_aliases_case_insensitive_identifiers_and_fallback() {
    let cases = [
        ("note", "note"),
        ("abstract", "abstract"),
        ("summary", "abstract"),
        ("tldr", "abstract"),
        ("info", "info"),
        ("TODO", "todo"),
        ("hint", "tip"),
        ("important", "tip"),
        ("check", "success"),
        ("done", "success"),
        ("faq", "question"),
        ("help", "question"),
        ("caution", "warning"),
        ("attention", "warning"),
        ("missing", "failure"),
        ("fail", "failure"),
        ("error", "danger"),
        ("bug", "bug"),
        ("example", "example"),
        ("cite", "quote"),
        ("custom", "note"),
    ];
    for (kind, style) in cases {
        assert_eq!(
            callout_header(&format!("[!{kind}]")).map(|h| h.style),
            Some(style),
            "{kind}"
        );
        let doc = format!("> [!{kind}]");
        assert_eq!(models(&doc).len(), 1, "{kind}");
    }
}

#[test]
fn supports_default_titles_title_only_callouts_folding_and_nested_callouts() {
    let tip = "> [!tip]";
    let tree = parse(tip);
    let block = &callout_blocks(tip, &tree, callout_models(tip, &tree)[0])[0];
    assert_eq!(
        (block.title, block.header.title.as_str(), block.body_from),
        (None, "Tip", None)
    );

    let doc = "> [!warning]+ Outer\n>\n> > [!question]- Inner\n> > Details.";
    let tree = parse(doc);
    let found = callout_models(doc, &tree);
    assert_eq!(found.len(), 1);
    let blocks = callout_blocks(doc, &tree, found[0]);
    assert_eq!(blocks.len(), 2);
    assert_eq!(
        blocks.iter().map(|b| b.header.fold).collect::<Vec<_>>(),
        [CalloutFold::Open, CalloutFold::Closed]
    );
    assert_eq!(blocks.iter().map(|b| b.depth).collect::<Vec<_>>(), [0, 1]);
    assert!(doc[blocks[1].body_from.unwrap()..blocks[1].to].contains("Details."));
}

#[test]
fn leaves_code_escaped_markers_and_normal_blockquotes_unchanged() {
    for source in [
        "```md\n> [!info] literal\n```",
        "> \\[!info] literal",
        "> Plain quotation\n> [!info] not a header",
        "`> [!info] literal`",
    ] {
        assert!(models(source).is_empty(), "{source:?}");
    }
}

#[test]
fn tracks_exact_source_ranges_without_reserializing_and_recognizes_callouts_inside_quotes() {
    let source = "Before\n\n> [!info] Title\n> Body.\n\nAfter";
    let found = models(source);
    assert_eq!(found, [CalloutModel { from: 8, to: 31 }]);
    assert_eq!(found[0].source(source), "> [!info] Title\n> Body.");
    assert_eq!(
        models("> Outer quote\n>\n> > [!tip] Nested\n> > Body.").len(),
        1
    );
}
