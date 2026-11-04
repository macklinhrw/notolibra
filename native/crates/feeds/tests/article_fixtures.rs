//! Saved articles' Markdown against Electron's own output: each case in
//! `fixtures/article-cases.json` was sanitized and converted by DOMPurify and
//! Turndown in the Electron app's hidden window
//! (`archive/electron/scripts/native-editor/capture-electron-feeds-articles.mjs`, which writes
//! `fixtures/article-expected.json`); the native conversion must match byte
//! for byte.

#[test]
fn article_markdown_matches_electron() {
    let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!("fixtures/article-cases.json")).unwrap();
    let expected: Vec<serde_json::Value> = serde_json::from_str(include_str!("fixtures/article-expected.json")).unwrap();
    assert_eq!(cases.len(), expected.len());
    let mut failures = Vec::new();
    for (case, want) in cases.iter().zip(&expected) {
        let name = case["name"].as_str().unwrap();
        let html = case["html"].as_str().unwrap();
        let link = case["link"].as_str();
        let got = feeds::article::body_markdown(Some(html), link, "(summary)");
        let want = want["markdown"].as_str().unwrap_or("(summary)");
        if got != want {
            failures.push(format!("── {name}\n  want: {want:?}\n  got:  {got:?}"));
        }
    }
    assert!(failures.is_empty(), "{} of {} differ:\n{}", failures.len(), cases.len(), failures.join("\n"));
}
