//! A visual for a chat's reply (`html_render`, docs/native-chat.md →
//! Visuals in replies): content in the explainer format, as a page Learn's
//! view draws. Agents write either the content alone (blocks and figures)
//! or a whole HTML document, as they would for T3 Code's `html_render`;
//! both become the same page.

/// The page for `html` (content, or a whole document) titled `title`:
/// the format's four head lines, then the content.
pub fn page(html: &str, title: &str) -> String {
    page_with_notes(html, title).0
}

/// [`page`], with notes on what an inline `<svg>` had that isn't drawn
/// (`svg::translate`).
pub fn page_with_notes(html: &str, title: &str) -> (String, Vec<String>) {
    let (html, notes) = super::svg::translate(html);
    (page_of(&html, title), notes)
}

fn page_of(html: &str, title: &str) -> String {
    let content = body_of(html);
    let title = if title.trim().is_empty() { title_of(html).unwrap_or_default() } else { title.trim().to_owned() };
    format!(
        "<!doctype html>\n<meta charset=\"utf-8\">\n<title>{}</title>\n<script src=\"{}\"></script>\n\n{}\n",
        escape(&title),
        super::RUNTIME_FILE,
        content.trim()
    )
}

/// A whole document's body, else the content as given; the head lines a
/// page in the format starts with are dropped (the page gets its own).
fn body_of(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let inner = match (lower.find("<body"), lower.rfind("</body>")) {
        (Some(open), close) => {
            let start = lower[open..].find('>').map_or(html.len(), |at| open + at + 1);
            &html[start..close.filter(|c| *c >= start).unwrap_or(html.len())]
        }
        (None, _) => html,
    };
    let mut out = Vec::new();
    for line in inner.lines() {
        let l = line.trim().to_ascii_lowercase();
        let head = l.starts_with("<!doctype")
            || l.starts_with("<meta charset")
            || l.starts_with("<html")
            || l == "</html>"
            || l.starts_with("<title>")
            || l == "<head>"
            || l == "</head>"
            || l.contains("src=\"explainer.js\"");
        if !head {
            out.push(line);
        }
    }
    out.join("\n")
}

fn title_of(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title>")? + 7;
    let end = start + lower[start..].find("</title>")?;
    Some(html[start..end].trim().to_owned()).filter(|t| !t.is_empty())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_alone_gets_the_head_lines() {
        let page = page("<p>Hi $x$</p>", "Growth");
        assert!(
            page.starts_with("<!doctype html>\n<meta charset=\"utf-8\">\n<title>Growth</title>\n<script src=\"explainer.js\"></script>"),
            "{page}"
        );
        assert!(page.contains("<p>Hi $x$</p>"));
        assert!(super::super::check(&page).is_empty(), "{:?}", super::super::check(&page));
    }

    #[test]
    fn a_whole_document_keeps_its_body_and_title() {
        let doc = "<!doctype html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>Loss</title>\n</head>\n<body>\n<p>Falls.</p>\n</body>\n</html>";
        let page = page(doc, "");
        assert!(page.contains("<title>Loss</title>") && page.contains("<p>Falls.</p>") && !page.contains("<body"), "{page}");
        assert_eq!(page.matches("<title>").count(), 1);
    }

    #[test]
    fn a_page_in_the_format_is_not_doubled() {
        let doc = "<!doctype html>\n<meta charset=\"utf-8\">\n<title>T</title>\n<script src=\"explainer.js\"></script>\n<p>x</p>";
        let page = page(doc, "T");
        assert_eq!(page.matches("explainer.js").count(), 1, "{page}");
    }
}
