//! The portable PDF source-link format and copy formats, as the Electron
//! app writes them (`src/pdf/links.ts`, `preferences.ts`, `annotations.ts`,
//! `annotation-browser.ts`). Both apps read and write the same Markdown:
//! `[[/path.pdf#page=N&selection=a,b,c,d&rect=x1,y1,x2,y2&color=Name|label]]`,
//! where the selection tuple counts PDF.js text items (`super::text`).

use note_model::embeds::{js_number as parse_number, search_params};
use note_model::frontmatter::js_number;
use note_model::rename::encode_uri_component;

/// `pdfColors`: the PDF++ palette the user installed (Yellow, Red, Note,
/// Important), as names and `#rrggbb` values. These are data of the link
/// format (`&color=Red`), not interface colours.
pub const COLORS: [(&str, &str); 4] = [("Yellow", "#ffd000"), ("Red", "#ea5252"), ("Note", "#086ddd"), ("Important", "#bb61e5")];

/// The highlight colour a location without one is painted in (`#ffd000`).
pub const DEFAULT_COLOR: &str = COLORS[0].1;

/// `copyFormats`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopyFormat {
    #[default]
    SameLine,
    Quote,
    Link,
    Callout,
    QuoteInCallout,
}

impl CopyFormat {
    pub const ALL: [CopyFormat; 5] = [CopyFormat::SameLine, CopyFormat::Quote, CopyFormat::Link, CopyFormat::Callout, CopyFormat::QuoteInCallout];

    pub fn label(self) -> &'static str {
        match self {
            CopyFormat::SameLine => "Same line",
            CopyFormat::Quote => "Quote",
            CopyFormat::Link => "Link",
            CopyFormat::Callout => "Callout",
            CopyFormat::QuoteInCallout => "Quote in callout",
        }
    }

    pub fn parse(value: &str) -> Option<CopyFormat> {
        CopyFormat::ALL.into_iter().find(|format| format.label() == value)
    }
}

/// `displayFormats`: the link's alias.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayFormat {
    TitleAndPage,
    #[default]
    Page,
    Text,
    None,
}

impl DisplayFormat {
    pub const ALL: [DisplayFormat; 4] = [DisplayFormat::TitleAndPage, DisplayFormat::Page, DisplayFormat::Text, DisplayFormat::None];

    pub fn label(self) -> &'static str {
        match self {
            DisplayFormat::TitleAndPage => "Title & page",
            DisplayFormat::Page => "Page",
            DisplayFormat::Text => "Text",
            DisplayFormat::None => "None",
        }
    }

    pub fn parse(value: &str) -> Option<DisplayFormat> {
        DisplayFormat::ALL.into_iter().find(|format| format.label() == value)
    }
}

/// `pdfColor`: a `#rrggbb` value as given, or a palette name's value.
pub fn pdf_color(value: Option<&str>) -> Option<String> {
    let value = value?;
    if value.len() == 7 && value.starts_with('#') && value[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(value.to_owned());
    }
    COLORS.iter().find(|(name, _)| name.eq_ignore_ascii_case(value)).map(|(_, hex)| (*hex).to_owned())
}

/// A colour's RGB channels, from `#rrggbb`.
pub fn rgb(hex: &str) -> Option<[u8; 3]> {
    let hex = hex.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let channel = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// The zoom choices of the toolbar's menu (`zoomValues`).
pub const ZOOM_VALUES: [&str; 9] = ["page-width", "page-fit", "0.5", "0.75", "1", "1.25", "1.5", "2", "3"];

/// `validZoom`: a preset, or a scale from 0.1 to 5 as its string; else
/// `page-width`.
pub fn valid_zoom(value: Option<&serde_json::Value>) -> String {
    match value {
        Some(serde_json::Value::String(text)) => {
            if matches!(text.as_str(), "page-width" | "page-fit" | "auto") {
                return text.clone();
            }
            let number = parse_number(text);
            if number.is_finite() && (0.1..=5.).contains(&number) {
                return js_number(number);
            }
            "page-width".into()
        }
        _ => "page-width".into(),
    }
}

/// A zoom value's menu label: `Fit width`, `Fit page` or a percentage.
pub fn zoom_label(value: &str) -> String {
    match value {
        "page-width" => "Fit width".into(),
        "page-fit" => "Fit page".into(),
        "auto" => "Automatic".into(),
        other => format!("{}%", js_number((parse_number(other) * 100.).round())),
    }
}

/// A selection: PDF.js text-item indices and UTF-16 offsets in them,
/// `startItem, startOffset, endItem, endOffset`.
pub type Selection = [u32; 4];

/// A rectangle in PDF user space, `x1, y1, x2, y2`.
pub type Rect = [f64; 4];

/// `PdfLocation`: what a fragment points at.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Location {
    pub page: u32,
    pub selection: Option<Selection>,
    pub rect: Option<Rect>,
    /// `#rrggbb` once read from a fragment; a palette name or value when
    /// building a link (as the Electron app passes the pane's choice).
    pub color: Option<String>,
}

/// `PdfPassage`: selected text on one page.
#[derive(Clone, Debug, PartialEq)]
pub struct Passage {
    pub page: u32,
    pub selection: Selection,
    pub text: String,
}

/// `pdfLocation(fragment)`.
pub fn location(fragment: &str) -> Location {
    let params = search_params(fragment.strip_prefix('#').unwrap_or(fragment));
    let get = |name: &str| params.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
    let page = get("page").map(parse_number).unwrap_or(0.);
    let mut result = Location { page: if page.fract() == 0. && page > 0. && page <= 9_007_199_254_740_991. { page as u32 } else { 1 }, ..Location::default() };
    result.color = pdf_color(get("color"));
    if let Some(raw) = get("rect") {
        let parts: Vec<&str> = raw.split(',').collect();
        if parts.iter().all(|part| !part.trim().is_empty()) && parts.len() == 4 {
            let r: Vec<f64> = parts.into_iter().map(parse_number).collect();
            if r.iter().all(|v| v.is_finite()) && r[0] < r[2] && r[1] < r[3] {
                result.rect = Some([r[0], r[1], r[2], r[3]]);
            }
        }
    }
    let Some(raw) = get("selection") else { return result };
    let parts: Vec<&str> = raw.split(',').collect();
    if parts.len() != 4 || parts.iter().any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit())) {
        return result;
    }
    let numbers: Vec<f64> = parts.iter().map(|part| parse_number(part)).collect();
    if numbers.iter().any(|n| *n > 9_007_199_254_740_991. || *n > u32::MAX as f64) {
        return result;
    }
    let [a, b, c, d] = [numbers[0] as u32, numbers[1] as u32, numbers[2] as u32, numbers[3] as u32];
    if a > c || (a == c && b >= d) {
        return result;
    }
    result.selection = Some([a, b, c, d]);
    result
}

/// The file's title: its name without `.pdf`.
pub fn title(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.len().checked_sub(4) {
        Some(at) if name.is_char_boundary(at) && name[at..].eq_ignore_ascii_case(".pdf") => name[..at].to_owned(),
        _ => name.to_owned(),
    }
}

fn clean_alias(text: &str) -> String {
    text.chars().map(|c| if matches!(c, '[' | ']' | '|' | '\r' | '\n') { ' ' } else { c }).collect()
}

/// `pdfSourceLink(path, page, selection, { color, rect, display })`.
/// `display: None` is the default `Title, page N`; `Some("")` no alias.
pub fn source_link(path: &str, page: u32, selection: Option<Selection>, color: Option<&str>, rect: Option<Rect>, display: Option<&str>) -> String {
    let target: Vec<String> = path.split('/').map(encode_uri_component).collect();
    let display = match display {
        None => format!("{}, page {page}", clean_alias(&title(path))),
        Some(display) => clean_alias(display),
    };
    let mut link = format!("[[/{}#page={page}", target.join("/"));
    if let Some(s) = selection {
        link.push_str(&format!("&selection={},{},{},{}", s[0], s[1], s[2], s[3]));
    }
    if let Some(r) = rect {
        link.push_str(&format!("&rect={}", r.iter().map(|v| js_number(*v)).collect::<Vec<_>>().join(",")));
    }
    if pdf_color(color).is_some() {
        link.push_str(&format!("&color={}", encode_uri_component(color.unwrap_or_default())));
    }
    if !display.is_empty() {
        link.push('|');
        link.push_str(&display);
    }
    link.push_str("]]");
    link
}

/// `text.trim().split(/\r?\n/)`.
fn lines(text: &str) -> Vec<&str> {
    text.trim().split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line)).collect()
}

/// `formattedCapture`: a passage or area in the chosen copy format.
pub fn formatted_capture(path: &str, location: &Location, text: &str, format: CopyFormat, display: DisplayFormat, page_label: Option<&str>) -> String {
    let page_label = page_label.map(str::to_owned).unwrap_or_else(|| location.page.to_string());
    let name = title(path);
    let label = match display {
        DisplayFormat::TitleAndPage => format!("{name}, p.{page_label}"),
        DisplayFormat::Page => format!("p.{page_label}"),
        DisplayFormat::Text => text.to_owned(),
        DisplayFormat::None => String::new(),
    };
    let link = source_link(path, location.page, location.selection, location.color.as_deref(), location.rect, Some(&label));
    if format == CopyFormat::Link || text.trim().is_empty() {
        return link;
    }
    let lines = lines(text);
    match format {
        CopyFormat::SameLine => format!("“{}” ({link})", lines.join(" ")),
        CopyFormat::Quote => format!("{}\n\n{link}", lines.iter().map(|line| format!("> {line}")).collect::<Vec<_>>().join("\n")),
        _ => {
            let nested = format == CopyFormat::QuoteInCallout;
            let color = location.color.as_deref().map(|c| format!("|{}", c.replacen('#', "", 1))).unwrap_or_default();
            let body = lines.iter().map(|line| format!("{} {line}", if nested { "> >" } else { ">" })).collect::<Vec<_>>().join("\n");
            format!("> [!PDF{color}] {link}\n{body}{}", if nested { "\n> \n> " } else { "" })
        }
    }
}

/// `pdfQuote`: each passage as a blockquote and its source link.
pub fn quote(path: &str, passages: &[Passage]) -> String {
    passages
        .iter()
        .map(|p| {
            let quoted = lines(&p.text).iter().map(|line| format!("> {line}")).collect::<Vec<_>>().join("\n");
            format!("{quoted}\n\n{}", source_link(path, p.page, Some(p.selection), None, None, None))
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// `annotationLocationKey`: identity by page, selection and rectangle,
/// whatever the colour (several notes can refer to one passage).
pub fn location_key(location: &Location) -> String {
    let selection = location.selection.map(|s| format!("[{},{},{},{}]", s[0], s[1], s[2], s[3])).unwrap_or_else(|| "null".into());
    let rect = location.rect.map(|r| format!("[{}]", r.iter().map(|v| js_number(*v)).collect::<Vec<_>>().join(","))).unwrap_or_else(|| "null".into());
    format!("[{},{selection},{rect}]", location.page)
}

/// `annotationFragment`: the fragment that shows a location.
pub fn location_fragment(location: &Location) -> String {
    let mut fragment = format!("page={}", location.page);
    if let Some(s) = location.selection {
        fragment.push_str(&format!("&selection={},{},{},{}", s[0], s[1], s[2], s[3]));
    }
    if let Some(r) = location.rect {
        fragment.push_str(&format!("&rect={}", r.iter().map(|v| js_number(*v)).collect::<Vec<_>>().join(",")));
    }
    if let Some(color) = &location.color {
        fragment.push_str(&format!("&color={}", encode_uri_component(color)));
    }
    fragment
}

/// `PdfAnnotation`: a note's reference to a location in this PDF.
#[derive(Clone, Debug, PartialEq)]
pub struct Annotation {
    pub location: Location,
    /// The source note, vault-relative.
    pub path: String,
    pub title: String,
    /// Byte offset of the reference in the note (`position`).
    pub position: usize,
    pub preview: String,
    pub context: Vec<String>,
}

/// `annotationKind`.
pub fn annotation_kind(item: &Annotation) -> &'static str {
    if item.location.selection.is_some() {
        "Highlight"
    } else if item.location.rect.is_some() {
        "Area"
    } else {
        "Page link"
    }
}

/// `AnnotationScope`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Page,
    Highlight,
    Area,
    Link,
}

impl Scope {
    pub const ALL: [(Scope, &'static str); 5] = [(Scope::All, "All references"), (Scope::Page, "Current page"), (Scope::Highlight, "Highlights"), (Scope::Area, "Areas"), (Scope::Link, "Page links")];
}

/// `AnnotationGroup`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Grouping {
    #[default]
    Page,
    Note,
}

/// `localeCompare`, approximated: case-insensitive first, then exact.
fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b))
}

/// `browseAnnotations`: filter by highlight selection, scope and search
/// terms, then sort by page or by source note.
pub fn browse<'a>(items: &'a [Annotation], query: &str, scope: Scope, current: u32, selected: &[String], grouping: Grouping) -> Vec<&'a Annotation> {
    let terms: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
    let mut filtered: Vec<&Annotation> = items
        .iter()
        .filter(|item| {
            if !selected.is_empty() && !selected.contains(&location_key(&item.location)) {
                return false;
            }
            let l = &item.location;
            match scope {
                Scope::Page if l.page != current => return false,
                Scope::Highlight if l.selection.is_none() => return false,
                Scope::Area if l.rect.is_none() => return false,
                Scope::Link if l.selection.is_some() || l.rect.is_some() => return false,
                _ => {}
            }
            if terms.is_empty() {
                return true;
            }
            let text = format!("{} {} {} {} page {}", item.title, item.path, item.preview, item.context.join(" "), l.page).to_lowercase();
            terms.iter().all(|term| text.contains(term.as_str()))
        })
        .collect();
    filtered.sort_by(|a, b| match grouping {
        Grouping::Note => compare(&a.title, &b.title)
            .then_with(|| compare(&a.path, &b.path))
            .then(a.location.page.cmp(&b.location.page))
            .then(a.position.cmp(&b.position)),
        Grouping::Page => a.location.page.cmp(&b.location.page).then_with(|| compare(&a.path, &b.path)).then(a.position.cmp(&b.position)),
    });
    filtered
}

/// `annotationGroups`: consecutive items by page or by note, in order.
pub fn groups<'a>(items: &[&'a Annotation], grouping: Grouping) -> Vec<(String, Option<String>, Vec<&'a Annotation>)> {
    let mut groups: Vec<(String, String, Option<String>, Vec<&Annotation>)> = Vec::new();
    for item in items {
        let key = match grouping {
            Grouping::Page => item.location.page.to_string(),
            Grouping::Note => item.path.clone(),
        };
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(group) => group.3.push(item),
            None => {
                let (label, path) = match grouping {
                    Grouping::Page => (format!("Page {}", item.location.page), None),
                    Grouping::Note => (item.title.clone(), Some(item.path.clone())),
                };
                groups.push((key, label, path, vec![item]));
            }
        }
    }
    groups.into_iter().map(|(_, label, path, items)| (label, path, items)).collect()
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_fragments_like_pdf_location() {
        assert_eq!(location("page=2&selection=2,0,2,27"), Location { page: 2, selection: Some([2, 0, 2, 27]), ..Default::default() });
        assert_eq!(location("#page=0").page, 1);
        assert_eq!(location("page=x").page, 1);
        assert_eq!(location("selection=1,2,3").selection, None);
        assert_eq!(location("page=3&selection=4,5,4,5").selection, None, "empty selections are refused");
        assert_eq!(location("page=3&selection=5,0,4,9").selection, None);
        let l = location("page=2&rect=60,350,300,490&color=Red");
        assert_eq!(l.rect, Some([60., 350., 300., 490.]));
        assert_eq!(l.color.as_deref(), Some("#ea5252"));
        assert_eq!(location("page=2&rect=60,,300,490").rect, None);
        assert_eq!(location("page=2&rect=300,350,60,490").rect, None);
        assert_eq!(location("page=2&color=%23086ddd").color.as_deref(), Some("#086ddd"));
        assert_eq!(location("page=2&color=teal").color, None);
    }

    #[test]
    fn writes_source_links() {
        assert_eq!(source_link("Reading.pdf", 2, Some([2, 0, 2, 27]), None, None, None), "[[/Reading.pdf#page=2&selection=2,0,2,27|Reading, page 2]]");
        assert_eq!(source_link("Papers/A b.pdf", 3, None, Some("Red"), None, Some("p.3")), "[[/Papers/A%20b.pdf#page=3&color=Red|p.3]]");
        assert_eq!(source_link("x.PDF", 1, None, Some("teal"), Some([60.5, 350., 300.25, 490.]), Some("")), "[[/x.PDF#page=1&rect=60.5,350,300.25,490]]");
        assert_eq!(source_link("[odd]|name.pdf", 1, None, None, None, None), "[[/%5Bodd%5D%7Cname.pdf#page=1| odd  name, page 1]]");
    }

    #[test]
    fn formats_captures() {
        let location = Location { page: 2, selection: Some([2, 0, 2, 27]), rect: None, color: Some("Red".into()) };
        let text = "A useful passage on page 2.";
        assert_eq!(
            formatted_capture("Reading.pdf", &location, text, CopyFormat::SameLine, DisplayFormat::Page, None),
            "“A useful passage on page 2.” ([[/Reading.pdf#page=2&selection=2,0,2,27&color=Red|p.2]])"
        );
        assert_eq!(
            formatted_capture("Reading.pdf", &location, "one\r\ntwo", CopyFormat::Quote, DisplayFormat::TitleAndPage, Some("ii")),
            "> one\n> two\n\n[[/Reading.pdf#page=2&selection=2,0,2,27&color=Red|Reading, p.ii]]"
        );
        assert_eq!(
            formatted_capture("Reading.pdf", &location, text, CopyFormat::Callout, DisplayFormat::TitleAndPage, None),
            "> [!PDF|Red] [[/Reading.pdf#page=2&selection=2,0,2,27&color=Red|Reading, p.2]]\n> A useful passage on page 2."
        );
        assert_eq!(
            formatted_capture("Reading.pdf", &Location { color: Some("#ffd000".into()), ..location.clone() }, text, CopyFormat::QuoteInCallout, DisplayFormat::None, None),
            "> [!PDF|ffd000] [[/Reading.pdf#page=2&selection=2,0,2,27&color=%23ffd000]]\n> > A useful passage on page 2.\n> \n> "
        );
        let area = Location { page: 2, selection: None, rect: Some([60., 350., 300., 490.]), color: None };
        assert_eq!(formatted_capture("Reading.pdf", &area, "", CopyFormat::Quote, DisplayFormat::Page, None), "[[/Reading.pdf#page=2&rect=60,350,300,490|p.2]]");
    }

    #[test]
    fn quotes_passages_per_page() {
        let passages = [Passage { page: 2, selection: [2, 0, 2, 27], text: "A useful passage on page 2.".into() }, Passage { page: 3, selection: [0, 0, 0, 4], text: " Read\n".into() }];
        assert_eq!(
            quote("Reading.pdf", &passages),
            "> A useful passage on page 2.\n\n[[/Reading.pdf#page=2&selection=2,0,2,27|Reading, page 2]]\n\n> Read\n\n[[/Reading.pdf#page=3&selection=0,0,0,4|Reading, page 3]]"
        );
    }

    #[test]
    fn location_identity_ignores_colour() {
        let a = location("page=2&selection=2,0,2,27&color=Red");
        let b = location("page=2&selection=2,0,2,27");
        assert_eq!(location_key(&a), location_key(&b));
        assert_eq!(location_key(&a), "[2,[2,0,2,27],null]");
        assert_eq!(location_fragment(&a), "page=2&selection=2,0,2,27&color=%23ea5252");
        assert_eq!(location(&location_fragment(&a)), a, "fragments round-trip");
    }

    #[test]
    fn browses_annotations() {
        let item = |path: &str, title: &str, fragment: &str, position: usize, preview: &str| Annotation { location: location(fragment), path: path.into(), title: title.into(), position, preview: preview.into(), context: vec!["Notes".into()] };
        let items = vec![
            item("b.md", "Beta", "page=3&selection=1,0,1,4", 10, "quote three"),
            item("a.md", "Alpha", "page=2&rect=1,2,3,4", 5, "an area"),
            item("a.md", "Alpha", "page=2", 1, "page link"),
            item("c.md", "Alpha", "page=2&selection=1,0,1,4&color=Red", 7, "same passage"),
        ];
        let paths = |found: Vec<&Annotation>| found.iter().map(|i| format!("{}:{}", i.path, i.position)).collect::<Vec<_>>();
        assert_eq!(paths(browse(&items, "", Scope::All, 1, &[], Grouping::Page)), ["a.md:1", "a.md:5", "c.md:7", "b.md:10"]);
        assert_eq!(paths(browse(&items, "", Scope::Highlight, 1, &[], Grouping::Page)), ["c.md:7", "b.md:10"]);
        assert_eq!(paths(browse(&items, "", Scope::Link, 1, &[], Grouping::Page)), ["a.md:1"]);
        assert_eq!(paths(browse(&items, "", Scope::Page, 3, &[], Grouping::Page)), ["b.md:10"]);
        assert_eq!(paths(browse(&items, "page 2 area", Scope::All, 1, &[], Grouping::Page)), ["a.md:5"]);
        let key = location_key(&location("page=3&selection=1,0,1,4"));
        assert_eq!(paths(browse(&items, "", Scope::All, 1, std::slice::from_ref(&key), Grouping::Page)), ["b.md:10"]);
        let by_note = browse(&items, "", Scope::All, 1, &[], Grouping::Note);
        assert_eq!(paths(by_note.clone()), ["a.md:1", "a.md:5", "c.md:7", "b.md:10"]);
        let grouped = groups(&by_note, Grouping::Note);
        assert_eq!(grouped.iter().map(|g| (g.0.as_str(), g.1.as_deref(), g.2.len())).collect::<Vec<_>>(), [("Alpha", Some("a.md"), 2), ("Alpha", Some("c.md"), 1), ("Beta", Some("b.md"), 1)]);
    }

    #[test]
    fn reads_zoom_like_valid_zoom() {
        use serde_json::json;
        assert_eq!(valid_zoom(Some(&json!("page-fit"))), "page-fit");
        assert_eq!(valid_zoom(Some(&json!("1.3"))), "1.3");
        assert_eq!(valid_zoom(Some(&json!("9"))), "page-width");
        assert_eq!(valid_zoom(Some(&json!(1.3))), "page-width");
        assert_eq!(valid_zoom(None), "page-width");
        assert_eq!(zoom_label("0.75"), "75%");
        assert_eq!(zoom_label("page-width"), "Fit width");
    }
}
