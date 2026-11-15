//! The note a saved page becomes: its properties from Defuddle's metadata
//! (`source`, `author`, `published`, `site`, `description`), then the
//! Markdown. The app adds the vault's new-note properties (`date`, `tags`,
//! `aliases`, `related`) when it creates the file (`kind_notes::create`).

use serde::Deserialize;

/// What the page's script returns: Defuddle's result, plus the selection
/// when there is one.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Extracted {
    /// Defuddle's cleaned HTML of the page's content.
    pub content: String,
    pub title: String,
    pub author: String,
    pub published: String,
    pub site: String,
    pub description: String,
    pub domain: String,
    pub word_count: usize,
    /// The selected part of the page, as HTML, when something was selected.
    pub selection: Option<String>,
    /// Defuddle's time, in milliseconds.
    pub parse_time: f64,
    /// How the content was read: `defuddle` (`defuddle:<Extractor>` when a
    /// site extractor ran), `as-drawn` or `gmail`.
    pub method: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// The note's name (its file name without `.md`).
    pub title: String,
    /// Properties and body.
    pub text: String,
    /// The images the body shows, absolute.
    pub images: Vec<String>,
    /// Words in the body, to tell an empty extraction.
    pub words: usize,
}

/// The note for `extracted`, from the page at `url`.
pub fn make_note(extracted: &Extracted, url: &str) -> Note {
    let html = extracted.selection.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or(&extracted.content);
    let converted = crate::convert(html, Some(url));
    let mut properties = vec![format!("source: {}", quote(url))];
    for (key, value) in [
        ("author", one_line(&extracted.author)),
        ("published", published(&extracted.published)),
        ("site", one_line(&extracted.site)),
        ("description", one_line(&extracted.description)),
    ] {
        if !value.is_empty() {
            properties.push(format!("{key}: {}", quote(&value)));
        }
    }
    let body = converted.markdown.trim_end();
    let words = body.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
    let text = format!("---\n{}\n---\n{}{}", properties.join("\n"), body, if body.is_empty() { "" } else { "\n" });
    Note { title: file_title(&extracted.title, &extracted.domain, url), text, images: converted.images, words }
}

/// `text` with each image `saved` holds (its address, as `Note::images`
/// lists it, to a vault path) shown from the vault, `![[path]]`, instead.
pub fn embed_images(text: &str, saved: &std::collections::HashMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("![") {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let replaced = tail.find("](").and_then(|middle| {
            let after = &tail[middle + 2..];
            let end = after.find(')')?;
            let destination = &after[..end];
            let path = saved.iter().find(|(url, _)| crate::markdown::destination(url) == destination).map(|(_, path)| path)?;
            Some((format!("![[{path}]]"), middle + 2 + end + 1))
        });
        match replaced {
            Some((embed, length)) => {
                out.push_str(&embed);
                rest = &tail[length..];
            }
            None => {
                out.push_str("![");
                rest = &tail[2..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A title usable as a file name and as a link target: no filename or link
/// punctuation (`\ / : * ? " < > | # ^ [ ]`), single spaces, no leading or
/// trailing dot, at most 200 characters; else the page's address.
pub fn file_title(title: &str, domain: &str, url: &str) -> String {
    let clean = |text: &str| {
        let replaced: String = text.chars().map(|c| if "\\/:*?\"<>|#^[]".contains(c) || c.is_control() { ' ' } else { c }).collect();
        let collapsed = replaced.split_whitespace().collect::<Vec<_>>().join(" ");
        let trimmed = collapsed.trim_matches(|c: char| c == '.' || c.is_whitespace());
        trimmed.chars().take(200).collect::<String>().trim_end_matches(['.', ' ']).to_owned()
    };
    let name = clean(title);
    if !name.is_empty() {
        return name;
    }
    let fallback = if domain.is_empty() { url.split("://").nth(1).unwrap_or(url).to_owned() } else { domain.to_owned() };
    let name = clean(&fallback);
    if name.is_empty() { "Saved page".to_owned() } else { name }
}

/// `2024-12-31T…` → `2024-12-31`; other forms as written.
fn published(raw: &str) -> String {
    let raw = one_line(raw);
    let bytes = raw.as_bytes();
    let iso =
        bytes.len() >= 10 && bytes[..10].iter().enumerate().all(|(i, b)| if i == 4 || i == 7 { *b == b'-' } else { b.is_ascii_digit() });
    if iso { raw[..10].to_owned() } else { raw }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A YAML double-quoted scalar (JSON's string syntax is valid YAML).
fn quote(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_the_note_with_its_properties() {
        let extracted = Extracted {
            content: "<p>Hello <a href=\"/x\">there</a>.</p><img src=\"/a.png\" alt=\"A\">".into(),
            title: "My Post: A \"Story\" #1".into(),
            author: "Jane  Doe".into(),
            published: "2024-12-31T08:00:00.000Z".into(),
            site: "Example".into(),
            description: "A line\nbreak".into(),
            domain: "example.com".into(),
            ..Default::default()
        };
        let note = make_note(&extracted, "https://example.com/post");
        assert_eq!(note.title, "My Post A Story 1");
        assert_eq!(
            note.text,
            "---\nsource: \"https://example.com/post\"\nauthor: \"Jane Doe\"\npublished: \"2024-12-31\"\nsite: \"Example\"\ndescription: \"A line break\"\n---\nHello [there](https://example.com/x).\n\n![A](https://example.com/a.png)\n"
        );
        assert_eq!(note.images, ["https://example.com/a.png"]);
        assert_eq!(note.words, 3);
    }

    #[test]
    fn a_selection_is_saved_instead_of_the_page() {
        let extracted = Extracted {
            content: "<p>Whole page</p>".into(),
            selection: Some("<p>Just this</p>".into()),
            title: "T".into(),
            ..Default::default()
        };
        assert!(make_note(&extracted, "https://example.com/").text.ends_with("---\nJust this\n"));
    }

    #[test]
    fn saved_images_become_embeds() {
        let mut saved = std::collections::HashMap::new();
        saved.insert("https://example.com/a (1).png".to_owned(), "Saved pages/attachments/Post 1.png".to_owned());
        let text = "Intro ![A](https://example.com/a%20%281%29.png) and ![B](https://example.com/b.png)\n";
        assert_eq!(embed_images(text, &saved), "Intro ![[Saved pages/attachments/Post 1.png]] and ![B](https://example.com/b.png)\n");
    }

    #[test]
    fn titles_fall_back_to_the_address() {
        assert_eq!(file_title("  ...  ", "", "https://example.com/a/b"), "example.com a b");
        assert_eq!(file_title("", "news.example.org", "https://news.example.org/"), "news.example.org");
        assert_eq!(file_title("", "", ""), "Saved page");
        assert_eq!(file_title(&"x".repeat(300), "", "").len(), 200);
    }
}
