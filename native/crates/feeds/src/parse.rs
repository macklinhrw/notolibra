//! Feed documents (RSS 2.0, RSS 1.0/RDF, Atom and JSON Feed) into one
//! shape, a port of `src/feeds/parse.ts`: ids, links made absolute, dates,
//! authors, plain-text summaries, first images and audio enclosures; feed
//! discovery in HTML, a page's links for following it, and OPML. Article
//! HTML is kept as published and sanitized only where it is shown or saved
//! (`crate::article`).

use crate::js;
use crate::xml::{self, Element};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use url::Url;

/// A podcast episode or other attached media.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Media {
    pub url: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FeedItem {
    /// The publisher's id (guid, Atom id), else the link, else title and date.
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Milliseconds since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published: Option<i64>,
    /// Plain text, for the article list.
    pub summary: String,
    /// HTML, as published.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<Media>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParsedFeed {
    pub title: String,
    pub link: Option<String>,
    pub description: Option<String>,
    pub items: Vec<FeedItem>,
}

/// Not a feed, or not readable (`FeedFormatError`); the message is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedFormatError(pub String);

impl std::fmt::Display for FeedFormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FeedFormatError {}

fn not_a_feed() -> FeedFormatError {
    FeedFormatError("This address is not a feed.".into())
}

const NAMED: &[(&str, &str)] = &[
    ("amp", "&"),
    ("lt", "<"),
    ("gt", ">"),
    ("quot", "\""),
    ("apos", "'"),
    ("nbsp", " "),
    ("hellip", "…"),
    ("mdash", "—"),
    ("ndash", "–"),
    ("lsquo", "‘"),
    ("rsquo", "’"),
    ("ldquo", "“"),
    ("rdquo", "”"),
    ("middot", "·"),
    ("copy", "©"),
    ("reg", "®"),
    ("trade", "™"),
];

static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)&(#x[0-9a-f]+|#[0-9]+|[a-z]+);").unwrap());

/// `decodeEntities`: HTML entities left in text (titles are often escaped twice).
pub fn decode_entities(value: &str) -> String {
    ENTITY
        .replace_all(value, |caps: &regex::Captures<'_>| {
            let entity = &caps[1];
            let whole = caps[0].to_owned();
            if let Some(number) = entity.strip_prefix('#') {
                let code = match number.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => number.parse::<u32>().ok(),
                };
                return match code {
                    Some(code) if code > 0 && code < 0x110000 => char::from_u32(code).map(String::from).unwrap_or(whole),
                    _ => whole,
                };
            }
            let lower = entity.to_lowercase();
            NAMED.iter().find(|(name, _)| *name == lower).map_or(whole, |(_, text)| (*text).to_owned())
        })
        .into_owned()
}

/// Removes `<name …>…</name>` for each of `names` (case-insensitive, the
/// shortest close), as `/<(a|b)\b[\s\S]*?<\/\1>/gi` does, putting `with`
/// in its place.
pub(crate) fn strip_paired(html: &str, names: &[&str], word_boundary: bool, with: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    let mut copied = 0;
    while let Some(found) = lower[at..].find('<') {
        let start = at + found;
        let mut matched = None;
        for name in names {
            let rest = &lower[start + 1..];
            if !rest.starts_with(name) {
                continue;
            }
            let after = rest[name.len()..].chars().next();
            if word_boundary && after.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let close = format!("</{name}>");
            if let Some(end) = lower[start + 1 + name.len()..].find(&close) {
                matched = Some(start + 1 + name.len() + end + close.len());
                break;
            }
        }
        match matched {
            Some(end) => {
                out.push_str(&html[copied..start]);
                out.push_str(with);
                copied = end;
                at = end;
            }
            None => at = start + 1,
        }
    }
    out.push_str(&html[copied..]);
    out
}

static BREAKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<br\s*/?>|</(p|div|li|h\d)>").unwrap());
static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());

/// `plainText(html, limit)`: plain text from HTML, for titles and summaries.
pub fn plain_text(html: &str, limit: usize) -> String {
    let without = strip_paired(html, &["script", "style"], false, " ");
    let spaced = BREAKS.replace_all(&without, " ");
    let stripped = TAGS.replace_all(&spaced, "");
    let collapsed = js::collapse_spaces(&decode_entities(&stripped));
    let value = js::trim(&collapsed).to_owned();
    if limit > 0 && js::len(&value) > limit { format!("{}…", js::trim_end(js::slice_to(&value, limit - 1))) } else { value }
}

/// `absolute(url, base)`: an http(s) address, or nothing.
pub fn absolute(value: &str, base: Option<&str>) -> Option<String> {
    if value.is_empty() {
        return None;
    }
    let value = js::trim(value);
    let resolved = match base {
        Some(base) => Url::parse(base).ok()?.join(value).ok()?,
        None => Url::parse(value).ok()?,
    };
    matches!(resolved.scheme(), "http" | "https").then(|| resolved.to_string())
}

/// `new URL(url).hostname`.
pub fn hostname(value: &str) -> String {
    Url::parse(value).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default()
}

/// `Date.parse` for the dates feeds write: RFC 822/2822, ISO 8601 and a
/// few loose forms. Milliseconds since the epoch.
pub fn parse_date(value: &str) -> Option<i64> {
    use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone as _};
    let value = js::trim(value);
    if value.is_empty() {
        return None;
    }
    static ZONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+(UT|Z)$").unwrap());
    let value = ZONE.replace(value, " GMT").into_owned();
    if let Ok(time) = DateTime::parse_from_rfc3339(&value) {
        return Some(time.timestamp_millis());
    }
    if let Ok(time) = DateTime::parse_from_rfc2822(&value) {
        return Some(time.timestamp_millis());
    }
    // RFC 822 without the weekday's comma, or with a two-letter zone.
    for format in
        ["%Y-%m-%dT%H:%M:%S%.f%z", "%Y-%m-%dT%H:%M%z", "%Y-%m-%d %H:%M:%S%z", "%Y-%m-%d %H:%M:%S %z", "%a %b %d %Y %H:%M:%S GMT%z"]
    {
        if let Ok(time) = DateTime::parse_from_str(&value, format) {
            return Some(time.timestamp_millis());
        }
    }
    // A date alone is UTC midnight; a date and time without a zone is local.
    if let Ok(date) = NaiveDate::parse_from_str(&value, "%Y-%m-%d") {
        return Some(date.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis());
    }
    for format in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y/%m/%d %H:%M:%S",
        "%Y/%m/%d %H:%M",
        "%a, %d %b %Y %H:%M:%S",
        "%d %b %Y %H:%M:%S",
    ] {
        if let Ok(time) = NaiveDateTime::parse_from_str(&value, format) {
            return Local.from_local_datetime(&time).earliest().map(|t| t.timestamp_millis());
        }
    }
    for format in ["%B %d, %Y", "%b %d, %Y", "%d %B %Y", "%d %b %Y", "%Y/%m/%d"] {
        if let Ok(date) = NaiveDate::parse_from_str(&value, format) {
            return Local.from_local_datetime(&date.and_hms_opt(0, 0, 0)?).earliest().map(|t| t.timestamp_millis());
        }
    }
    None
}

static FIRST_IMAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)<img\b[^>]*?\ssrc=["']([^"']+)["']"#).unwrap());

/// The first image in some HTML, for list thumbnails.
fn first_image(html: Option<&str>, base: Option<&str>) -> Option<String> {
    let source = FIRST_IMAGE.captures(html?)?.get(1)?.as_str().to_owned();
    absolute(&decode_entities(&source), base)
}

static AUDIO_EXTENSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.(mp3|m4a|aac|ogg|opus)(\?|$)").unwrap());

/// An enclosure as `media` reads one: its url, type and length attributes.
struct Enclosure {
    url: String,
    kind: String,
    length: String,
}

fn media(enclosures: &[Enclosure], item: &Element, base: Option<&str>) -> (Option<String>, Option<Media>) {
    let (mut image, mut audio) = (None, None);
    for enclosure in enclosures {
        let Some(url) = absolute(&enclosure.url, base) else { continue };
        let kind = enclosure.kind.to_lowercase();
        if audio.is_none() && (kind.starts_with("audio/") || AUDIO_EXTENSION.is_match(&url)) {
            let length = js::to_number(&enclosure.length);
            audio = Some(Media {
                url,
                kind: if kind.is_empty() { "audio/mpeg".into() } else { kind },
                length: (length > 0.).then_some(length),
            });
        } else if image.is_none() && kind.starts_with("image/") {
            image = Some(url);
        }
    }
    let thumbnail = item
        .all("media:thumbnail")
        .chain(item.all("media:content").filter(|node| node.attr("medium") == "image" || node.attr("type").starts_with("image/")))
        .next();
    if image.is_none()
        && let Some(thumbnail) = thumbnail
    {
        image = absolute(thumbnail.attr("url"), base);
    }
    if image.is_none()
        && let Some(itunes) = item.child("itunes:image")
    {
        image = absolute(itunes.attr("href"), base);
    }
    (image, audio)
}

/// What `finish` takes: an item before its id, title and summary are settled.
#[derive(Default)]
struct Draft {
    id: Option<String>,
    title: String,
    link: Option<String>,
    author: Option<String>,
    published: Option<i64>,
    summary: String,
    content: Option<String>,
    image: Option<String>,
    audio: Option<Media>,
}

fn non_empty(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

fn finish(item: Draft) -> FeedItem {
    let fallback = if !item.summary.is_empty() { item.summary.clone() } else { item.content.clone().unwrap_or_default() };
    let title = non_empty(plain_text(&item.title, 0)).or_else(|| non_empty(plain_text(&fallback, 80))).unwrap_or_else(|| "Untitled".into());
    let summary = plain_text(&fallback, 280);
    let id = item
        .id
        .as_deref()
        .map(js::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .or_else(|| item.link.clone().filter(|link| !link.is_empty()))
        .unwrap_or_else(|| format!("{title}|{}", item.published.map(|p| p.to_string()).unwrap_or_default()));
    let image = item.image.clone().or_else(|| first_image(item.content.as_deref().or(Some(item.summary.as_str())), item.link.as_deref()));
    FeedItem {
        id,
        title,
        link: item.link,
        author: item.author,
        published: item.published,
        summary,
        content: item.content,
        image,
        audio: item.audio,
    }
}

fn rss(channel: &Element, items: Vec<&Element>, url: &str) -> ParsedFeed {
    let link = channel.all("link").find(|node| !node.has_attr("rel")).map(Element::text).and_then(|text| absolute(&text, Some(url)));
    let description = channel.text_of("description");
    ParsedFeed {
        title: non_empty(plain_text(&channel.text_of("title"), 0)).unwrap_or_else(|| hostname(url)),
        link: link.clone(),
        description: (!description.is_empty()).then(|| plain_text(&description, 280)),
        items: items
            .into_iter()
            .map(|item| {
                let guid = item.child("guid");
                let permalink = guid.is_none_or(|guid| guid.attr("isPermaLink") != "false");
                let raw_link = item
                    .all("link")
                    .next()
                    .map(Element::text)
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| if permalink { item.text_of("guid") } else { String::new() });
                let item_link = absolute(&raw_link, Some(link.as_deref().unwrap_or(url)));
                let encoded = item.text_of("content:encoded");
                let description = item.text_of("description");
                let author = non_empty(item.text_of("dc:creator")).or_else(|| non_empty(item.text_of("author")));
                let date = non_empty(item.text_of("pubDate")).unwrap_or_else(|| item.text_of("dc:date"));
                let enclosures: Vec<Enclosure> = item
                    .all("enclosure")
                    .map(|e| Enclosure { url: e.attr("url").into(), kind: e.attr("type").into(), length: e.attr("length").into() })
                    .collect();
                let base = item_link.clone().or(link.clone()).unwrap_or_else(|| url.to_owned());
                let (image, audio) = media(&enclosures, item, Some(&base));
                finish(Draft {
                    id: non_empty(item.text_of("guid")),
                    title: item.text_of("title"),
                    link: item_link,
                    author: author.map(|a| plain_text(&a, 0)),
                    published: parse_date(&date),
                    content: non_empty(encoded).or_else(|| non_empty(description.clone())),
                    summary: description,
                    image,
                    audio,
                })
            })
            .collect(),
    }
}

/// `alternate(links)`: the HTML link.
fn alternate<'a>(links: impl Iterator<Item = &'a Element>) -> Option<&'a Element> {
    links.into_iter().find(|node| {
        let rel = if node.attr("rel").is_empty() { "alternate" } else { node.attr("rel") };
        rel == "alternate" && (node.attr("type").is_empty() || node.attr("type").contains("html"))
    })
}

fn atom(feed: &Element, url: &str) -> ParsedFeed {
    let link = alternate(feed.all("link")).and_then(|node| absolute(node.attr("href"), Some(url)));
    let subtitle = feed.text_of("subtitle");
    ParsedFeed {
        title: non_empty(plain_text(&feed.text_of("title"), 0)).unwrap_or_else(|| hostname(url)),
        link: link.clone(),
        description: (!subtitle.is_empty()).then(|| plain_text(&subtitle, 280)),
        items: feed
            .all("entry")
            .map(|entry| {
                let item_link =
                    alternate(entry.all("link")).and_then(|node| absolute(node.attr("href"), Some(link.as_deref().unwrap_or(url))));
                let enclosures: Vec<Enclosure> = entry
                    .all("link")
                    .filter(|node| node.attr("rel") == "enclosure")
                    .map(|node| Enclosure {
                        url: node.attr("href").into(),
                        kind: node.attr("type").into(),
                        length: node.attr("length").into(),
                    })
                    .collect();
                let author = entry.child("author").or_else(|| feed.child("author")).map(|a| a.text_of("name")).filter(|n| !n.is_empty());
                let published = parse_date(&entry.text_of("published")).or_else(|| parse_date(&entry.text_of("updated")));
                let base = item_link.clone().unwrap_or_else(|| url.to_owned());
                let (image, audio) = media(&enclosures, entry, Some(&base));
                finish(Draft {
                    id: non_empty(entry.text_of("id")),
                    title: entry.text_of("title"),
                    link: item_link,
                    author: author.map(|a| plain_text(&a, 0)),
                    published,
                    summary: entry.text_of("summary"),
                    content: non_empty(entry.text_of("content")).or_else(|| non_empty(entry.text_of("summary"))),
                    image,
                    audio,
                })
            })
            .collect(),
    }
}

fn json(feed: &serde_json::Map<String, serde_json::Value>, url: &str) -> ParsedFeed {
    use serde_json::Value;
    let field = |map: &serde_json::Map<String, Value>, key: &str| map.get(key).filter(|v| !v.is_null()).cloned();
    let string_of = |value: Option<Value>| value.map(|v| js::json_string(&v)).unwrap_or_default();
    let link = absolute(&string_of(field(feed, "home_page_url")), Some(url));
    let items: Vec<serde_json::Map<String, Value>> = match feed.get("items") {
        Some(Value::Array(items)) => items.iter().map(|item| item.as_object().cloned().unwrap_or_default()).collect(),
        _ => Vec::new(),
    };
    let description = field(feed, "description").filter(js::truthy);
    ParsedFeed {
        title: non_empty(plain_text(&string_of(field(feed, "title")), 0)).unwrap_or_else(|| hostname(url)),
        link: link.clone(),
        description: description.map(|d| plain_text(&js::json_string(&d), 280)),
        items: items
            .iter()
            .map(|item| {
                let item_link =
                    absolute(&string_of(field(item, "url").or_else(|| field(item, "external_url"))), Some(link.as_deref().unwrap_or(url)));
                let base = item_link.clone().unwrap_or_else(|| url.to_owned());
                let authors: Vec<Value> = match item.get("authors") {
                    Some(Value::Array(list)) => list.clone(),
                    _ => item.get("author").filter(|a| js::truthy(a)).cloned().into_iter().collect(),
                };
                let author = authors.first().and_then(|a| a.get("name")).filter(|n| js::truthy(n)).map(js::json_string);
                let attachment = match item.get("attachments") {
                    Some(Value::Array(list)) => list
                        .iter()
                        .find(|entry| {
                            entry.get("mime_type").map(js::json_string).unwrap_or_else(|| "undefined".into()).starts_with("audio/")
                        })
                        .cloned(),
                    _ => None,
                };
                let audio = attachment.as_ref().and_then(|attachment| {
                    let address = attachment.get("url").filter(|u| js::truthy(u)).map(js::json_string)?;
                    let url = absolute(&address, Some(&base))?;
                    let length = attachment.get("size_in_bytes").filter(|s| js::truthy(s)).and_then(Value::as_f64);
                    Some(Media { url, kind: attachment.get("mime_type").map(js::json_string).unwrap_or_default(), length })
                });
                let published = parse_date(&string_of(field(item, "date_published").or_else(|| field(item, "date_modified"))));
                let html = string_of(field(item, "content_html"));
                let content = non_empty(html).or_else(|| {
                    item.get("content_text").filter(|t| js::truthy(t)).map(|text| {
                        let text = js::json_string(text).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                        format!("<p>{text}</p>")
                    })
                });
                let image = item
                    .get("image")
                    .filter(|v| js::truthy(v))
                    .or_else(|| item.get("banner_image").filter(|v| js::truthy(v)))
                    .and_then(|value| absolute(&js::json_string(value), Some(&base)));
                finish(Draft {
                    id: item.get("id").map(js::json_string),
                    title: string_of(field(item, "title")),
                    link: item_link,
                    author,
                    published,
                    summary: string_of(field(item, "summary")),
                    content,
                    image,
                    audio,
                })
            })
            .collect(),
    }
}

/// `parseFeed(body, url)`: a feed document fetched from `url`; an error
/// when it is not a feed.
pub fn parse_feed(body: &str, url: &str) -> Result<ParsedFeed, FeedFormatError> {
    let trimmed = js::trim_start(body.strip_prefix('\u{feff}').unwrap_or(body));
    if trimmed.starts_with('{') {
        let value: serde_json::Value =
            serde_json::from_str(trimmed).map_err(|_| FeedFormatError("This address returned invalid JSON.".into()))?;
        if let Some(object) = value.as_object()
            && object.get("version").map(js::json_string).is_some_and(|v| v.contains("jsonfeed.org"))
        {
            return Ok(json(object, url));
        }
        return Err(not_a_feed());
    }
    if !trimmed.starts_with('<') {
        return Err(not_a_feed());
    }
    let roots = xml::parse(&escape_stray_ampersands(trimmed)).map_err(|_| FeedFormatError("This feed could not be read.".into()))?;
    if let Some(root) = roots.iter().find(|r| r.name == "rss")
        && let Some(channel) = root.child("channel")
    {
        return Ok(rss(channel, channel.all("item").collect(), url));
    }
    if let Some(feed) = roots.iter().find(|r| r.name == "feed") {
        return Ok(atom(feed, url));
    }
    if let Some(rdf) = roots.iter().find(|r| r.name == "rdf:RDF") {
        let empty = Element::default();
        return Ok(rss(rdf.child("channel").unwrap_or(&empty), rdf.all("item").collect(), url));
    }
    Err(not_a_feed())
}

/// A bare `&` (as in `AT&T`), which fast-xml-parser keeps as text, written
/// as `&amp;` so the XML reader takes it; CDATA and comments untouched.
fn escape_stray_ampersands(text: &str) -> std::borrow::Cow<'_, str> {
    static REFERENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^&(#x[0-9a-fA-F]+|#[0-9]+|[A-Za-z][A-Za-z0-9._-]*);").unwrap());
    if !text.contains('&') {
        return text.into();
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if rest.starts_with("<![CDATA[") {
            let end = rest.find("]]>").map_or(rest.len(), |e| e + 3);
            out.push_str(&rest[..end]);
            at += end;
        } else if rest.starts_with("<!--") {
            let end = rest.find("-->").map_or(rest.len(), |e| e + 3);
            out.push_str(&rest[..end]);
            at += end;
        } else if rest.starts_with('&') {
            if REFERENCE.is_match(rest) {
                out.push('&');
            } else {
                out.push_str("&amp;");
            }
            at += 1;
        } else {
            let next = rest[1..].find(['<', '&']).map_or(rest.len(), |n| n + 1);
            out.push_str(&rest[..next]);
            at += next;
        }
    }
    out.into()
}

static LINK_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<link\b[^>]*>").unwrap());
static REL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)\srel=["']?([^"'>]+)"#).unwrap());
static TYPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)\stype=["']?([^"'>\s]+)"#).unwrap());
static HREF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)\shref=["']([^"']+)["']|\shref=([^\s>]+)"#).unwrap());
static FEED_TYPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(rss|atom|feed)\+xml|feed\+json|application/json").unwrap());

/// `discoverFeeds`: feed addresses a web page advertises, in page order.
pub fn discover_feeds(html: &str, base: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for tag in LINK_TAG.find_iter(html) {
        let tag = tag.as_str();
        let rel = REL.captures(tag).map(|c| c[1].to_lowercase()).unwrap_or_default();
        let kind = TYPE.captures(tag).map(|c| c[1].to_lowercase()).unwrap_or_default();
        let Some(href) = HREF.captures(tag) else { continue };
        if !rel.split_whitespace().any(|r| r == "alternate") || !FEED_TYPE.is_match(&kind) {
            continue;
        }
        let raw = href.get(1).or_else(|| href.get(2)).map_or("", |m| m.as_str());
        if let Some(url) = absolute(&decode_entities(raw), Some(base))
            && !found.contains(&url)
        {
            found.push(url);
        }
    }
    found
}

/// `commonFeedPaths`: the usual locations to try.
pub const COMMON_FEED_PATHS: [&str; 7] = ["/feed", "/rss", "/rss.xml", "/feed.xml", "/atom.xml", "/index.xml", "/feed.json"];

/// One OPML subscription.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpmlFeed {
    pub title: String,
    pub url: String,
    pub folder: String,
}

/// `parseOpml`: outlines with an `xmlUrl`, grouped by their enclosing
/// outline's title.
pub fn parse_opml(body: &str) -> Result<Vec<OpmlFeed>, FeedFormatError> {
    let not_opml = || FeedFormatError("This file is not OPML.".into());
    let roots =
        xml::parse(&escape_stray_ampersands(js::trim_start(body.strip_prefix('\u{feff}').unwrap_or(body)))).map_err(|_| not_opml())?;
    let body = roots.iter().find(|r| r.name == "opml").and_then(|opml| opml.child("body")).ok_or_else(not_opml)?;
    let mut result: Vec<OpmlFeed> = Vec::new();
    fn walk(outlines: &[&Element], folder: &str, result: &mut Vec<OpmlFeed>) {
        for outline in outlines {
            let url = absolute(outline.attr("xmlUrl"), None);
            let title = decode_entities(if outline.attr("title").is_empty() { outline.attr("text") } else { outline.attr("title") });
            match url {
                Some(url) => {
                    if !result.iter().any(|item| item.url == url) {
                        let title = if title.is_empty() { hostname(&url) } else { title };
                        result.push(OpmlFeed { title, url, folder: folder.to_owned() });
                    }
                }
                None => {
                    let children: Vec<&Element> = outline.all("outline").collect();
                    walk(&children, if folder.is_empty() { &title } else { folder }, result);
                }
            }
        }
    }
    let outlines: Vec<&Element> = body.all("outline").collect();
    walk(&outlines, "", &mut result);
    Ok(result)
}

static TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<title[^>]*>([\s\S]*?)</title>").unwrap());

/// `pageTitle`: a page's title, for following a site that has no feed.
pub fn page_title(html: &str) -> String {
    plain_text(TITLE.captures(html).and_then(|c| c.get(1)).map_or("", |m| m.as_str()), 0)
}

static NAVIGATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(home|about|about us|contact|contact us|log ?in|sign ?in|sign ?up|register|subscribe|rss|feed|atom|privacy|privacy policy|terms|terms of (use|service)|cookies?|next|previous|prev|older|newer|more|read more|continue reading|menu|search|skip to (main )?content|top|back|share|tweet|comments?)$").unwrap()
});
static COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<!--[\s\S]*?-->").unwrap());
static ANCHOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)<a\b[^>]*?\shref\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))[^>]*>([\s\S]*?)</a>"#).unwrap());
static ASSET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.(png|jpe?g|gif|webp|svg|css|js|zip|mp3|mp4)$").unwrap());
static DIGITS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+$").unwrap());

/// A link a followed page lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageLink {
    pub title: String,
    pub link: String,
}

/// `pageLinks`: the links a page lists, for following a site without a
/// feed: same-site links with real titles, in page order, outside
/// navigation, headers and footers.
pub fn page_links(html: &str, address: &str) -> Vec<PageLink> {
    let Ok(base) = Url::parse(address) else { return Vec::new() };
    let site = base.host_str().unwrap_or_default().trim_start_matches("www.").to_owned();
    let body = COMMENT.replace_all(html, " ");
    let body = strip_paired(&body, &["script", "style", "noscript", "template", "svg"], true, " ");
    let body = strip_paired(&body, &["nav", "header", "footer", "aside"], true, " ");
    let mut links: Vec<PageLink> = Vec::new();
    for caps in ANCHOR.captures_iter(&body) {
        let raw = caps.get(1).or_else(|| caps.get(2)).or_else(|| caps.get(3)).map_or("", |m| m.as_str());
        let Ok(mut url) = base.join(&decode_entities(raw)) else { continue };
        url.set_fragment(None);
        let host = url.host_str().unwrap_or_default().trim_start_matches("www.").to_owned();
        if !matches!(url.scheme(), "http" | "https") || host != site && !host.ends_with(&format!(".{site}")) {
            continue;
        }
        if url.as_str() == base.as_str() || url.path() == "/" && url.query().is_none() || ASSET.is_match(url.path()) {
            continue;
        }
        let title = plain_text(&caps[4], 0);
        let length = js::len(&title);
        if !(4..=200).contains(&length) || NAVIGATION.is_match(&title) || DIGITS.is_match(&title) {
            continue;
        }
        let link = url.to_string();
        if links.iter().any(|item| item.link == link) {
            continue;
        }
        links.push(PageLink { title, link });
        if links.len() >= 300 {
            break;
        }
    }
    links
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rss_doc(items: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
<channel><title>Example &amp; Co</title><link>https://example.com/</link><description>Notes from &lt;b&gt;Example&lt;/b&gt;</description>{items}</channel></rss>"#
        )
    }
    pub(crate) const FIRST: &str = r#"<item><title>First post</title><link>/posts/1</link><guid isPermaLink="false">post-1</guid><pubDate>Sat, 26 Sep 2026 10:00:00 GMT</pubDate>
  <dc:creator>Ada</dc:creator><description>Short &lt;em&gt;summary&lt;/em&gt;</description><content:encoded><![CDATA[<p>Full <a href="/about">text</a></p><img src="/a.png">]]></content:encoded></item>"#;
    pub(crate) const EPISODE: &str = r#"<item><title>Episode 2026</title><link>https://example.com/ep</link><pubDate>Sun, 27 Sep 2026 08:00:00 +0000</pubDate>
  <enclosure url="https://cdn.example.com/ep.mp3" type="audio/mpeg" length="1234"/><itunes:image href="https://example.com/cover.jpg"/></item>"#;

    fn utc(y: i32, m: u32, d: u32, h: u32) -> i64 {
        chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, 0, 0).unwrap().and_utc().timestamp_millis()
    }

    #[test]
    fn reads_rss_with_content_authors_relative_links_and_podcast_enclosures() {
        let feed = parse_feed(&rss_doc(&format!("{FIRST}{EPISODE}")), "https://example.com/feed.xml").unwrap();
        assert_eq!(feed.title, "Example & Co");
        assert_eq!(feed.link.as_deref(), Some("https://example.com/"));
        assert_eq!(feed.description.as_deref(), Some("Notes from Example"));
        assert_eq!(
            feed.items[0],
            FeedItem {
                id: "post-1".into(),
                title: "First post".into(),
                link: Some("https://example.com/posts/1".into()),
                author: Some("Ada".into()),
                published: Some(utc(2026, 9, 26, 10)),
                summary: "Short summary".into(),
                content: Some(r#"<p>Full <a href="/about">text</a></p><img src="/a.png">"#.into()),
                image: Some("https://example.com/a.png".into()),
                audio: None,
            }
        );
        let episode = &feed.items[1];
        assert_eq!(episode.id, "https://example.com/ep");
        assert_eq!(episode.title, "Episode 2026");
        assert_eq!(
            episode.audio,
            Some(Media { url: "https://cdn.example.com/ep.mp3".into(), kind: "audio/mpeg".into(), length: Some(1234.) })
        );
        assert_eq!(episode.image.as_deref(), Some("https://example.com/cover.jpg"));
    }

    #[test]
    fn reads_atom_rdf_and_json_feed() {
        let atom = parse_feed(
            r#"<feed xmlns="http://www.w3.org/2005/Atom"><title type="html">Atom &amp;amp; Friends</title><link rel="self" href="/atom.xml"/><link href="https://blog.example/"/>
      <author><name>Grace</name></author>
      <entry><id>tag:blog,1</id><title>Hello</title><link rel="alternate" type="text/html" href="/hello"/><updated>2026-09-25T12:00:00Z</updated><summary>Hi there</summary><content type="html">&lt;p&gt;Body&lt;/p&gt;</content></entry></feed>"#,
            "https://blog.example/atom.xml",
        )
        .unwrap();
        assert_eq!(atom.title, "Atom & Friends");
        assert_eq!(atom.link.as_deref(), Some("https://blog.example/"));
        let entry = &atom.items[0];
        assert_eq!(
            (entry.id.as_str(), entry.title.as_str(), entry.link.as_deref(), entry.author.as_deref()),
            ("tag:blog,1", "Hello", Some("https://blog.example/hello"), Some("Grace"))
        );
        assert_eq!(
            (entry.published, entry.summary.as_str(), entry.content.as_deref()),
            (Some(utc(2026, 9, 25, 12)), "Hi there", Some("<p>Body</p>"))
        );
        let rdf = parse_feed(
            r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns="http://purl.org/rss/1.0/"><channel><title>Old school</title><link>https://old.example/</link></channel>
      <item><title>Item</title><link>https://old.example/1</link><description>Words</description></item></rdf:RDF>"#,
            "https://old.example/rss",
        )
        .unwrap();
        assert_eq!(rdf.items.len(), 1);
        assert_eq!(
            (rdf.items[0].title.as_str(), rdf.items[0].link.as_deref(), rdf.items[0].summary.as_str()),
            ("Item", Some("https://old.example/1"), "Words")
        );
        let json = parse_feed(
            r#"{"version":"https://jsonfeed.org/version/1.1","title":"JSON","home_page_url":"https://json.example/","items":[{"id":1,"url":"/one","content_text":"a < b","date_published":"2026-09-24T00:00:00Z","authors":[{"name":"Lin"}]}]}"#,
            "https://json.example/feed.json",
        )
        .unwrap();
        let item = &json.items[0];
        assert_eq!(
            (item.id.as_str(), item.title.as_str(), item.link.as_deref(), item.content.as_deref(), item.author.as_deref()),
            ("1", "a < b", Some("https://json.example/one"), Some("<p>a &lt; b</p>"), Some("Lin"))
        );
    }

    #[test]
    fn rejects_what_is_not_a_feed_and_decodes_text() {
        assert_eq!(parse_feed("<html><body>Hi</body></html>", "https://x.example/").unwrap_err().0, "This address is not a feed.");
        assert_eq!(parse_feed(r#"{"a":1}"#, "https://x.example/").unwrap_err().0, "This address is not a feed.");
        assert_eq!(parse_feed("{oops", "https://x.example/").unwrap_err().0, "This address returned invalid JSON.");
        assert_eq!(parse_feed("plain words", "https://x.example/").unwrap_err().0, "This address is not a feed.");
        assert_eq!(
            parse_feed("<rss><channel><item><title>a</item></channel></rss>", "https://x.example/").unwrap_err().0,
            "This feed could not be read."
        );
        assert_eq!(decode_entities("It&#8217;s &amp;amp; &hellip;"), "It’s &amp; …");
        assert_eq!(plain_text("<p>One</p><p>two <b>three</b></p><script>x</script>", 9), "One two…");
    }

    #[test]
    fn tolerates_what_real_feeds_get_wrong() {
        // A bare ampersand, an HTML entity, a BOM, a missing channel title,
        // items without links or dates, and a document cut short.
        let feed = parse_feed("\u{feff}  <rss><channel><link>https://w.example/</link><item><title>AT&T &nbsp;news</title><description>Text only</description></item><item><description>&lt;p&gt;Only a body that is long enough to be cut into a title of eighty characters at most, then more&lt;/p&gt;</description></item>", "https://w.example/rss").unwrap();
        assert_eq!(feed.title, "w.example");
        assert_eq!(feed.items[0].title, "AT&T news");
        assert_eq!(feed.items[0].id, "AT&T news|");
        assert!(js::len(&feed.items[1].title) <= 80);
        assert!(feed.items[1].title.ends_with('…'));
        // Dates in the forms feeds use.
        assert_eq!(parse_date("Sat, 26 Sep 2026 10:00:00 UT"), Some(utc(2026, 9, 26, 10)));
        assert_eq!(parse_date("Sat, 26 Sep 2026 10:00:00 Z"), Some(utc(2026, 9, 26, 10)));
        assert_eq!(parse_date("Sat, 26 Sep 2026 06:00:00 EDT"), Some(utc(2026, 9, 26, 10)));
        assert_eq!(parse_date("2026-09-26T12:00:00+02:00"), Some(utc(2026, 9, 26, 10)));
        assert_eq!(parse_date("2026-09-26"), Some(utc(2026, 9, 26, 0)));
        assert_eq!(parse_date("someday"), None);
    }

    #[test]
    fn finds_feeds_a_page_advertises_and_reads_opml() {
        assert_eq!(
            discover_feeds(
                r#"<head><link rel="stylesheet" href="/s.css"><link rel="alternate" type="application/rss+xml" title="RSS" href="/feed.xml">
      <link type="application/atom+xml" rel="alternate" href="https://cdn.example/atom?x=1&amp;y=2"></head>"#,
                "https://site.example/blog/"
            ),
            ["https://site.example/feed.xml", "https://cdn.example/atom?x=1&y=2"]
        );
        assert_eq!(
            parse_opml(
                r#"<opml version="2.0"><body><outline text="Tech"><outline type="rss" text="A" xmlUrl="https://a.example/rss"/><outline text="B" title="Bee" xmlUrl="https://b.example/rss"/></outline>
      <outline text="Loose" xmlUrl="https://c.example/feed"/></body></opml>"#
            )
            .unwrap(),
            [
                OpmlFeed { title: "A".into(), url: "https://a.example/rss".into(), folder: "Tech".into() },
                OpmlFeed { title: "Bee".into(), url: "https://b.example/rss".into(), folder: "Tech".into() },
                OpmlFeed { title: "Loose".into(), url: "https://c.example/feed".into(), folder: "".into() },
            ]
        );
        assert_eq!(parse_opml("<html/>").unwrap_err().0, "This file is not OPML.");
    }

    pub(crate) fn essays(extra: &str) -> String {
        format!(
            r#"<html><head><title>Essays</title></head><body><nav><a href="/">Home</a><a href="/about.html">About the author</a></nav>
    {extra}<a href="powerful.html">Making Startups Powerful</a><br><a href="greatwork.html">How to Do Great Work</a><a href="greatwork.html#top">How to Do Great Work</a>
    <a href="https://elsewhere.example/x">Somewhere else entirely</a><a href="rss.html">RSS</a><a href="kids.html"><font size=2>Having Kids</font></a><footer><a href="/terms.html">Terms of use here</a></footer></body></html>"#
        )
    }

    #[test]
    fn follows_the_links_a_page_lists_outside_navigation() {
        let links = page_links(&essays(""), "https://www.pg.example/articles.html");
        assert_eq!(
            links,
            [
                PageLink { title: "Making Startups Powerful".into(), link: "https://www.pg.example/powerful.html".into() },
                PageLink { title: "How to Do Great Work".into(), link: "https://www.pg.example/greatwork.html".into() },
                PageLink { title: "Having Kids".into(), link: "https://www.pg.example/kids.html".into() },
            ]
        );
        assert_eq!(page_title(&essays("")), "Essays");
    }
}
