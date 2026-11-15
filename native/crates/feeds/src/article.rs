//! Articles shown and saved (`src/feeds/article.ts`): the saved note,
//! `articleNote`, byte for byte, its file name, `articleName`
//! (`electron/note-creation.ts`), and the Markdown the reader shows.
//!
//! **The reader shows Markdown, not HTML.** Electron shows the sanitized
//! HTML in its page; the native reader converts the same sanitized DOM
//! with the same Turndown rules it saves with and shows the result in the
//! note editor's Reading view. What you read is exactly what Save as note
//! writes, in the note typography and theme, with selection, link clicks
//! and images (lazy, without a referrer) the editor already has, and no
//! second layout engine or network fetcher for article pages. HTML that
//! Markdown can't express (table cell spans, floats, colours) is lost in
//! both, as it is from the saved note in Electron.

use crate::js;
use crate::parse::Media;

/// What an article note is made from (`FeedArticle`).
#[derive(Clone, Debug, Default)]
pub struct ArticleText<'a> {
    pub title: &'a str,
    pub link: Option<&'a str>,
    pub author: Option<&'a str>,
    /// Milliseconds since the epoch.
    pub published: Option<i64>,
    /// HTML as published.
    pub content: Option<&'a str>,
    pub summary: &'a str,
    pub media: Option<&'a Media>,
}

/// The article's body as Markdown: the sanitized content through Turndown,
/// trimmed, or the summary when there is no content (`articleNote`'s body).
pub fn body_markdown(content: Option<&str>, link: Option<&str>, summary: &str) -> String {
    let Some(content) = content.filter(|c| !c.is_empty()) else { return summary.to_owned() };
    let dom = crate::sanitize::sanitize(content, link);
    if dom.nodes[crate::dom::Dom::ROOT].first.is_none() {
        // `sanitizeArticle` returned '': nothing but forbidden markup.
        return summary.to_owned();
    }
    js::trim(&crate::turndown::turndown(dom)).to_owned()
}

/// Whether the sanitized content shows anything (else the reader shows the
/// summary and "Read on …", as Electron's does for an empty `content`).
pub fn has_content(content: Option<&str>, link: Option<&str>) -> bool {
    content
        .filter(|c| !c.is_empty())
        .is_some_and(|content| crate::sanitize::sanitize(content, link).nodes[crate::dom::Dom::ROOT].first.is_some())
}

/// The local day of a time, `YYYY-MM-DD` (`day` in article.ts).
pub fn local_day(time: i64) -> String {
    use chrono::TimeZone as _;
    chrono::Local.timestamp_millis_opt(time).single().map(|t| t.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

/// `articleNote(article, feedTitle)`: a saved article as a note: its source
/// in properties, a title linking to the original, then the text as
/// Markdown and, for an episode, its audio.
pub fn article_note(article: &ArticleText<'_>, feed_title: &str) -> String {
    let mut properties = Vec::new();
    if let Some(link) = article.link.filter(|l| !l.is_empty()) {
        properties.push(format!("source: {}", js::quote(link)));
    }
    properties.push(format!("feed: {}", js::quote(feed_title)));
    if let Some(author) = article.author.filter(|a| !a.is_empty()) {
        properties.push(format!("author: {}", js::quote(author)));
    }
    if let Some(published) = article.published.filter(|p| *p != 0) {
        properties.push(format!("published: {}", js::quote(&local_day(published))));
    }
    let body = body_markdown(article.content, article.link, article.summary);
    let media = article.media.map(|m| format!("\n\n[Listen to the episode]({})", m.url)).unwrap_or_default();
    let heading = match article.link.filter(|l| !l.is_empty()) {
        Some(link) => {
            let escaped: String =
                article.title.chars().flat_map(|c| if matches!(c, '[' | ']') { vec!['\\', c] } else { vec![c] }).collect();
            format!("# [{escaped}]({link})")
        }
        None => format!("# {}", article.title),
    };
    format!("---\n{}\n---\n{heading}\n\n{body}{media}\n", properties.join("\n"))
}

/// `articleName`: a web title as a file name: filename punctuation becomes
/// spaces, and titles past 120 characters are shortened at a word.
pub fn article_name(value: &str) -> String {
    let replaced: String = value
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '#' | '^' | '[' | ']') || (c as u32) < 0x20 {
                ' '
            } else {
                c
            }
        })
        .collect();
    let collapsed = js::collapse_spaces(&replaced);
    let trimmed = js::trim(&collapsed);
    let name = js::trim(trimmed.trim_matches('.')).to_owned();
    if js::len(&name) <= 120 {
        return name;
    }
    let cut = js::slice_to(&name, 120);
    // `.replace(/\s+\S*$/, '')`: the last space and the word after it.
    let shortened = match cut.rfind(js::is_space) {
        Some(at) => {
            let mut start = at;
            while let Some(prev) = cut[..start].chars().next_back().filter(|c| js::is_space(*c)) {
                start -= prev.len_utf8();
            }
            js::trim(&cut[..start]).to_owned()
        }
        None => js::trim(cut).to_owned(),
    };
    if shortened.is_empty() { cut.to_owned() } else { shortened }
}

/// The Markdown the reader shows below its header: the body, or the
/// summary with a pointer to the original when the feed carries no text.
pub fn reader_markdown(article: &ArticleText<'_>) -> String {
    if has_content(article.content, article.link) {
        body_markdown(article.content, article.link, article.summary)
    } else if article.summary.is_empty() {
        "This feed doesn’t include the article’s text.".to_owned()
    } else {
        crate::turndown::escape_markdown(article.summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_saved_articles_as_electron_does() {
        assert_eq!(article_name("What is \"AI\"? A 2026 / 2027 review: part #1 [draft]"), "What is AI A 2026 2027 review part 1 draft");
        let long = format!("{}end", "word ".repeat(40));
        let name = article_name(&long);
        assert!(js::len(&name) <= 120, "{name}");
        assert!(name.ends_with("word"));
        assert_eq!(article_name("...dots..."), "dots");
        assert_eq!(article_name(&"x".repeat(130)).len(), 120);
    }

    #[test]
    fn writes_the_saved_note() {
        let media = Media { url: "https://cdn.example/ep.mp3".into(), kind: "audio/mpeg".into(), length: None };
        let note = article_note(
            &ArticleText {
                title: "Post [1]",
                link: Some("https://example.com/posts/1"),
                author: Some("Ada \"A\""),
                published: Some(local_noon(2026, 9, 26)),
                content: Some(
                    "<p>First <strong>bold</strong> with <a href=\"/about\">a link</a>.</p><script>x</script><img src=\"/img.png\" alt=\"Pixel\">",
                ),
                summary: "Summary",
                media: Some(&media),
            },
            "Local Blog",
        );
        assert_eq!(
            note,
            "---\nsource: \"https://example.com/posts/1\"\nfeed: \"Local Blog\"\nauthor: \"Ada \\\"A\\\"\"\npublished: \"2026-09-26\"\n---\n# [Post \\[1\\]](https://example.com/posts/1)\n\nFirst **bold** with [a link](https://example.com/about).\n\n![Pixel](https://example.com/img.png)\n\n[Listen to the episode](https://cdn.example/ep.mp3)\n"
        );
        let bare = article_note(&ArticleText { title: "Untitled", summary: "Only a summary", ..Default::default() }, "Feed");
        assert_eq!(bare, "---\nfeed: \"Feed\"\n---\n# Untitled\n\nOnly a summary\n");
        assert_eq!(
            reader_markdown(&ArticleText { title: "x", content: Some("<script>x</script>"), summary: "*Short*", ..Default::default() }),
            "\\*Short\\*"
        );
    }

    fn local_noon(y: i32, m: u32, d: u32) -> i64 {
        use chrono::TimeZone as _;
        chrono::Local.with_ymd_and_hms(y, m, d, 12, 0, 0).unwrap().timestamp_millis()
    }
}
