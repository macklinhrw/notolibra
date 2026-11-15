//! The Subscriptions note (`src/feeds/subscriptions.ts`): one link per
//! feed, with `##` headings as folders, in the feeds folder. It can be
//! edited by hand and is the authority; the applet's adds, imports, renames
//! and removals are line edits that keep every other byte.
//!
//! ```markdown
//! # Subscriptions
//!
//! - [Simon Willison’s Weblog](https://simonwillison.net/atom/everything/)
//!
//! ## News
//! - [Hacker News](https://hnrss.org/frontpage)
//! ```

use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subscription {
    pub title: String,
    pub url: String,
    pub folder: String,
    /// Its line in the note (0-based).
    pub line: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    pub subscriptions: Vec<Subscription>,
    pub folders: Vec<String>,
}

/// `defaultFeedsFolder`.
pub const DEFAULT_FOLDER: &str = "Feeds";

/// `feedsFolderOf`: the setting, or `Feeds`, without outer slashes.
pub fn folder_of(setting: &str) -> String {
    let value = if setting.is_empty() { DEFAULT_FOLDER } else { setting };
    value.trim_matches('/').to_owned()
}

/// `subscriptionsPath`.
pub fn path(setting: &str) -> String {
    format!("{}/Subscriptions.md", folder_of(setting))
}

static MARKDOWN_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\s*[-*+]\s+\[((?:\\.|[^\]\\])*)\]\(<?(https?://[^\s)>]+)>?\)\s*$").unwrap());
static BARE_LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*[-*+]\s+<?(https?://[^\s>]+)>?\s*$").unwrap());
static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^##\s+(.+?)\s*#*\s*$").unwrap());
static TOP_HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#\s").unwrap());
static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(`{3,}|~{3,})").unwrap());
static ESCAPED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\(.)").unwrap());

fn unescape(value: &str) -> String {
    ESCAPED.replace_all(value, "$1").into_owned()
}

fn escape(value: &str) -> String {
    let escaped: String = value.chars().flat_map(|c| if matches!(c, '\\' | '[' | ']') { vec!['\\', c] } else { vec![c] }).collect();
    crate::js::trim(&crate::js::collapse_spaces(&escaped)).to_owned()
}

/// A heading line's folder name.
fn heading(line: &str) -> Option<String> {
    HEADING.captures(line).map(|c| crate::js::trim(&c[1]).to_owned())
}

/// `parseSubscriptions`: the feeds with their folders, outside frontmatter
/// and code.
pub fn parse(content: &str) -> Parsed {
    let mut parsed = Parsed::default();
    let lines: Vec<&str> = content.split('\n').collect();
    let mut folder = String::new();
    let mut fence: Option<String> = None;
    let mut index = 0;
    if lines.first() == Some(&"---")
        && let Some(close) = lines.iter().skip(1).position(|l| *l == "---")
    {
        index = close + 2;
    }
    while index < lines.len() {
        let line = lines[index];
        if let Some(marker) = FENCE.captures(line).map(|c| c[1].to_owned()) {
            match &fence {
                None => fence = Some(marker),
                Some(open) if marker.starts_with(open.as_str()) => fence = None,
                Some(_) => {}
            }
            index += 1;
            continue;
        }
        if fence.is_some() {
            index += 1;
            continue;
        }
        if let Some(name) = heading(line) {
            if !parsed.folders.contains(&name) {
                parsed.folders.push(name.clone());
            }
            folder = name;
            index += 1;
            continue;
        }
        if TOP_HEADING.is_match(line) {
            folder.clear();
            index += 1;
            continue;
        }
        let (title, url) = if let Some(link) = MARKDOWN_LINK.captures(line) {
            let url = link[2].to_owned();
            let title = unescape(&link[1]);
            let title = crate::js::trim(&title).to_owned();
            (if title.is_empty() { crate::parse::hostname(&url) } else { title }, url)
        } else if let Some(bare) = BARE_LINK.captures(line) {
            let url = bare[1].to_owned();
            (crate::parse::hostname(&url), url)
        } else {
            index += 1;
            continue;
        };
        if !parsed.subscriptions.iter().any(|item| item.url == url) {
            parsed.subscriptions.push(Subscription { title, url, folder: folder.clone(), line: index });
        }
        index += 1;
    }
    parsed
}

/// `subscriptionLine`.
pub fn line(title: &str, url: &str) -> String {
    format!("- [{}]({url})", escape(title))
}

fn trim_end_spaces(text: &str) -> &str {
    crate::js::trim_end(text)
}

/// `addSubscription`: a feed at the end of its folder, the folder's
/// heading created at the end of the note; unfiled feeds go before the
/// first folder. A feed already listed changes nothing.
pub fn add(content: &str, title: &str, url: &str, folder: &str) -> String {
    let parsed = parse(content);
    if parsed.subscriptions.iter().any(|item| item.url == url) {
        return content.to_owned();
    }
    let mut lines: Vec<String> = content.split('\n').map(str::to_owned).collect();
    let new_line = line(title, url);
    if let Some(last) = parsed.subscriptions.iter().filter(|item| item.folder == folder).next_back() {
        lines.insert(last.line + 1, new_line);
        return lines.join("\n");
    }
    if folder.is_empty() {
        if let Some(first) = lines.iter().position(|text| HEADING.is_match(text)) {
            lines.splice(first..first, [new_line, String::new()]);
            return lines.join("\n");
        }
        let body = trim_end_spaces(content);
        return format!("{body}{}{new_line}\n", if body.is_empty() { "" } else { "\n\n" });
    }
    if let Some(at) = lines.iter().position(|text| heading(text).as_deref() == Some(folder)) {
        lines.insert(at + 1, new_line);
        return lines.join("\n");
    }
    let body = trim_end_spaces(content);
    format!("{body}{}## {folder}\n{new_line}\n", if body.is_empty() { "" } else { "\n\n" })
}

/// `removeSubscription`: the feed's line, removed.
pub fn remove(content: &str, url: &str) -> String {
    let Some(found) = parse(content).subscriptions.into_iter().find(|item| item.url == url) else { return content.to_owned() };
    let mut lines: Vec<&str> = content.split('\n').collect();
    lines.remove(found.line);
    lines.join("\n")
}

/// `renameSubscription`: the feed's line with a new title, its indent kept.
pub fn rename(content: &str, url: &str, title: &str) -> String {
    let found = parse(content).subscriptions.into_iter().find(|item| item.url == url);
    let Some(found) = found.filter(|_| !crate::js::trim(title).is_empty()) else { return content.to_owned() };
    let mut lines: Vec<String> = content.split('\n').map(str::to_owned).collect();
    let current = &lines[found.line];
    let indent = current.find(|c: char| !c.is_whitespace()).unwrap_or(current.len());
    lines[found.line] = format!("{}{}", &current[..indent], line(title, url));
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &str = "---\ntags: []\n---\n# Subscriptions\n\n- [Example \\[blog\\]](https://example.com/feed.xml)\n- https://bare.example/rss\n\n## News\n- [HN](https://hnrss.org/frontpage)\n\n```\n- [Code](https://code.example/rss)\n```\n";

    #[test]
    fn reads_feeds_with_their_folders_outside_code() {
        let parsed = parse(NOTE);
        assert_eq!(parsed.folders, ["News"]);
        assert_eq!(
            parsed.subscriptions,
            [
                Subscription { title: "Example [blog]".into(), url: "https://example.com/feed.xml".into(), folder: "".into(), line: 5 },
                Subscription { title: "bare.example".into(), url: "https://bare.example/rss".into(), folder: "".into(), line: 6 },
                Subscription { title: "HN".into(), url: "https://hnrss.org/frontpage".into(), folder: "News".into(), line: 9 },
            ]
        );
        assert_eq!(path(""), "Feeds/Subscriptions.md");
        assert_eq!(path("/Reading/Feeds/"), "Reading/Feeds/Subscriptions.md");
    }

    #[test]
    fn adds_to_the_right_folder_removes_and_renames() {
        let added = add(NOTE, "Lobsters", "https://lobste.rs/rss", "News");
        assert!(added.contains("- [HN](https://hnrss.org/frontpage)\n- [Lobsters](https://lobste.rs/rss)\n"));
        assert_eq!(add(&added, "Again", "https://lobste.rs/rss", "News"), added);
        assert!(add(NOTE, "Top", "https://top.example/rss", "").contains("- https://bare.example/rss\n- [Top](https://top.example/rss)\n"));
        assert!(
            add(NOTE, "Papers", "https://arxiv.example/rss", "Research")
                .ends_with("```\n\n## Research\n- [Papers](https://arxiv.example/rss)\n")
        );
        assert_eq!(add("# Subscriptions\n", "One", "https://one.example/rss", ""), "# Subscriptions\n\n- [One](https://one.example/rss)\n");
        assert!(!remove(NOTE, "https://hnrss.org/frontpage").contains("HN"));
        assert!(rename(NOTE, "https://bare.example/rss", "Bare").contains("- [Bare](https://bare.example/rss)\n"));
        // Titles are escaped and flattened; a note with folders gets new unfiled feeds above them.
        assert_eq!(line(" A [b]\n c ", "https://x.example/"), "- [A \\[b\\] c](https://x.example/)");
        let folders_only = "# Subscriptions\n\n## News\n- [HN](https://hnrss.org/frontpage)\n";
        assert_eq!(
            add(folders_only, "Top", "https://top.example/rss", ""),
            "# Subscriptions\n\n- [Top](https://top.example/rss)\n\n## News\n- [HN](https://hnrss.org/frontpage)\n"
        );
        assert_eq!(
            add(folders_only, "Lob", "https://lobste.rs/rss", "Code"),
            "# Subscriptions\n\n## News\n- [HN](https://hnrss.org/frontpage)\n\n## Code\n- [Lob](https://lobste.rs/rss)\n"
        );
        // A round trip through the note keeps every feed.
        let mut note = "# Subscriptions\n".to_owned();
        for (title, url, folder) in
            [("A", "https://a.example/rss", ""), ("B", "https://b.example/rss", "Tech"), ("C", "https://c.example/rss", "")]
        {
            note = add(&note, title, url, folder);
        }
        let parsed = parse(&note);
        assert_eq!(
            parsed.subscriptions.iter().map(|s| (s.title.as_str(), s.folder.as_str())).collect::<Vec<_>>(),
            [("A", ""), ("C", ""), ("B", "Tech")]
        );
    }
}
