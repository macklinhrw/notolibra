//! Reader preferences: `src/epub/preferences.ts` (the values, defaults and
//! `readPreferences`' sanitizing) and `src/epub/book-styles.ts` (the book
//! frame's CSS and the spread rule). Values are semantic levels, so a later
//! engine or theme can remap their meaning; storage is the caller's.

use crate::bionic::Strength;
use crate::js;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

macro_rules! levels {
    ($(#[$doc:meta])* $name:ident { $($variant:ident = $id:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name {
            $(#[serde(rename = $id)] $variant),+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// The JSON spelling.
            pub fn id(self) -> &'static str {
                match self {
                    $($name::$variant => $id),+
                }
            }

            pub fn from_id(id: &str) -> Option<$name> {
                $name::ALL.iter().copied().find(|value| value.id() == id)
            }

            /// `pick(options, value, fallback)`.
            fn pick(value: Option<&Value>, fallback: $name) -> $name {
                value.and_then(Value::as_str).and_then($name::from_id).unwrap_or(fallback)
            }
        }
    };
}

levels!(
    /// `pageThemes`.
    PageTheme { App = "app", Paper = "paper", Sepia = "sepia", Night = "night" }
);
levels!(
    /// `bookFonts`.
    BookFont { Original = "original", Charter = "charter", Iowan = "iowan", Sans = "sans" }
);
levels!(
    /// `columnWidths`.
    ColumnWidth { Narrow = "narrow", Medium = "medium", Wide = "wide" }
);
levels!(
    /// `lineSpacings`.
    LineSpacing { Tight = "tight", Normal = "normal", Loose = "loose" }
);
levels!(
    /// `spreads`.
    Spread { Auto = "auto", Single = "single" }
);
levels!(
    /// `contrasts`.
    Contrast { Soft = "soft", Normal = "normal", Crisp = "crisp" }
);

impl ColumnWidth {
    /// `columnPixels`.
    pub fn pixels(self) -> f32 {
        match self {
            ColumnWidth::Narrow => 560.,
            ColumnWidth::Medium => 680.,
            ColumnWidth::Wide => 800.,
        }
    }
}

impl LineSpacing {
    /// `lineHeights`.
    pub fn height(self) -> f64 {
        match self {
            LineSpacing::Tight => 1.45,
            LineSpacing::Normal => 1.65,
            LineSpacing::Loose => 1.9,
        }
    }
}

impl Contrast {
    /// `contrastMix`: how far text mixes toward the page, percent of text.
    pub fn mix(self) -> u32 {
        match self {
            Contrast::Soft => 74,
            Contrast::Normal => 88,
            Contrast::Crisp => 100,
        }
    }
}

impl BookFont {
    /// `fontStacks`; `None` for the publisher's fonts.
    pub fn stack(self) -> Option<&'static str> {
        match self {
            BookFont::Original => None,
            BookFont::Charter => Some("Charter, 'Bitstream Charter', 'Sitka Text', Georgia, serif"),
            BookFont::Iowan => Some("'Iowan Old Style', 'Palatino Linotype', Palatino, 'Book Antiqua', Georgia, serif"),
            BookFont::Sans => Some("-apple-system, BlinkMacSystemFont, 'Segoe UI', Inter, sans-serif"),
        }
    }
}

/// `paragraphSpacings`: the book's own spacing, or `em` below paragraphs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParagraphSpacing {
    Book,
    Lines(f32),
}

/// `paragraphSpacings`: `'book', 0, .5, 1, 1.5`.
pub const PARAGRAPH_SPACINGS: [ParagraphSpacing; 5] = [
    ParagraphSpacing::Book,
    ParagraphSpacing::Lines(0.),
    ParagraphSpacing::Lines(0.5),
    ParagraphSpacing::Lines(1.),
    ParagraphSpacing::Lines(1.5),
];

impl ParagraphSpacing {
    /// The JSON value: `"book"` or the number.
    pub fn to_json(self) -> Value {
        match self {
            ParagraphSpacing::Book => json!("book"),
            ParagraphSpacing::Lines(lines) if lines.fract() == 0.0 => json!(lines as i64),
            ParagraphSpacing::Lines(lines) => json!(lines as f64),
        }
    }

    /// One of [`PARAGRAPH_SPACINGS`], from its JSON value.
    pub fn from_json(value: &Value) -> Option<ParagraphSpacing> {
        match value {
            Value::String(text) if text == "book" => Some(ParagraphSpacing::Book),
            Value::Number(number) => {
                let number = number.as_f64()?;
                PARAGRAPH_SPACINGS.into_iter().find(|spacing| matches!(spacing, ParagraphSpacing::Lines(lines) if *lines as f64 == number))
            }
            _ => None,
        }
    }
}

impl Serialize for ParagraphSpacing {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_json().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ParagraphSpacing {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        ParagraphSpacing::from_json(&value).ok_or_else(|| serde::de::Error::custom("expected \"book\", 0, 0.5, 1 or 1.5"))
    }
}

/// `minSize`, `maxSize`: text size in pixels.
pub const MIN_SIZE: u32 = 14;
pub const MAX_SIZE: u32 = 30;

/// `ReaderPreferences`: shared by every book in a vault.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReaderPreferences {
    pub size: u32,
    pub theme: PageTheme,
    pub font: BookFont,
    pub width: ColumnWidth,
    pub line_spacing: LineSpacing,
    pub paragraphs: ParagraphSpacing,
    pub contrast: Contrast,
    pub justify: bool,
    /// Emphasise the opening letters of each word (bionic reading).
    pub bionic: bool,
    /// How much of each word is emphasised.
    pub bionic_strength: Strength,
    pub spread: Spread,
}

impl Default for ReaderPreferences {
    /// `defaultPreferences`.
    fn default() -> Self {
        ReaderPreferences {
            size: 19,
            theme: PageTheme::App,
            font: BookFont::Charter,
            width: ColumnWidth::Medium,
            line_spacing: LineSpacing::Normal,
            paragraphs: ParagraphSpacing::Book,
            contrast: Contrast::Normal,
            justify: true,
            bionic: false,
            bionic_strength: Strength::Medium,
            spread: Spread::Auto,
        }
    }
}

impl ReaderPreferences {
    /// `readPreferences`' sanitizing of the stored JSON: each valid field
    /// kept, the size rounded and clamped, anything else the default.
    pub fn sanitize(value: &Value) -> ReaderPreferences {
        let d = ReaderPreferences::default();
        let Some(map) = value.as_object() else { return d };
        let get = |key: &str| map.get(key);
        let boolean = |key: &str, fallback: bool| get(key).and_then(Value::as_bool).unwrap_or(fallback);
        ReaderPreferences {
            size: get("size")
                .and_then(Value::as_f64)
                .filter(|size| size.is_finite())
                .map_or(d.size, |size| (size + 0.5).floor().clamp(MIN_SIZE as f64, MAX_SIZE as f64) as u32),
            theme: PageTheme::pick(get("theme"), d.theme),
            font: BookFont::pick(get("font"), d.font),
            width: ColumnWidth::pick(get("width"), d.width),
            line_spacing: LineSpacing::pick(get("lineSpacing"), d.line_spacing),
            paragraphs: get("paragraphs").and_then(ParagraphSpacing::from_json).unwrap_or(d.paragraphs),
            contrast: Contrast::pick(get("contrast"), d.contrast),
            justify: boolean("justify", d.justify),
            bionic: boolean("bionic", d.bionic),
            bionic_strength: get("bionicStrength").and_then(Value::as_str).and_then(Strength::from_id).unwrap_or(d.bionic_strength),
            spread: Spread::pick(get("spread"), d.spread),
        }
    }

    /// `JSON.stringify(value)`'s object, as `writePreferences` stores it.
    pub fn to_json(&self) -> Value {
        json!({
            "size": self.size,
            "theme": self.theme.id(),
            "font": self.font.id(),
            "width": self.width.id(),
            "lineSpacing": self.line_spacing.id(),
            "paragraphs": self.paragraphs.to_json(),
            "contrast": self.contrast.id(),
            "justify": self.justify,
            "bionic": self.bionic,
            "bionicStrength": self.bionic_strength.id(),
            "spread": self.spread.id(),
        })
    }
}

/// `sanitize(value)`: [`ReaderPreferences::sanitize`].
pub fn sanitize(value: &Value) -> ReaderPreferences {
    ReaderPreferences::sanitize(value)
}

/// The pane's resolved reader colours (`--reader-bg`, `--reader-text`,
/// `--reader-link`, `--reader-selection`, `--reader-scheme`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReaderColors {
    pub bg: String,
    pub text: String,
    pub link: String,
    pub selection: String,
    pub scheme: String,
}

/// `bookStyles(style, p)`: the book frame's CSS. Size, line height and
/// colour always apply; font family, paragraph margins and justification
/// are overridden only when chosen.
pub fn book_styles(colors: &ReaderColors, p: &ReaderPreferences) -> String {
    let background = js::trim(&colors.bg);
    let ink = format!("color-mix(in oklab, {} {}%, {background})", js::trim(&colors.text), p.contrast.mix());
    let scheme = js::trim(&colors.scheme);
    let scheme = if scheme.is_empty() { "dark" } else { scheme };
    let line = js::number(p.line_spacing.height());
    let font = p
        .font
        .stack()
        .map(|stack| format!("body, body *:not(code, pre, kbd, samp, tt, svg, svg *) {{ font-family: {stack} !important; }}"))
        .unwrap_or_default();
    let paragraphs = match p.paragraphs {
        ParagraphSpacing::Lines(lines) => format!("p {{ margin-block: 0 {}em !important; }}", js::number(lines as f64)),
        ParagraphSpacing::Book => String::new(),
    };
    let (align, hyphens) = if p.justify { ("justify", "auto") } else { ("start", "manual") };
    let bionic = if p.bionic { format!("{} {{ font-weight: 600; }}", crate::cfi::INJECTED_TAG) } else { String::new() };
    format!(
        "html {{ color: {ink}; background: {background}; color-scheme: {scheme}; }}
    body {{ font-size: {size}px !important; }}
    html, body, p, li, blockquote, dd {{ line-height: {line} !important; }}
    body, p, li, h1, h2, h3, h4, h5, h6, blockquote, dd, dt, td, th, span, div {{ color: {ink} !important; background-color: transparent !important; }}
    {font}
    {paragraphs}
    p, li, blockquote, dd {{ text-align: {align}; hyphens: {hyphens}; -webkit-hyphens: {hyphens}; }}
    a {{ color: {link} !important; text-underline-offset: .15em; }}
    ::selection {{ background: {selection}; }}
    img, svg {{ max-width: 100%; }}
    {bionic}",
        size = p.size,
        link = js::trim(&colors.link),
        selection = js::trim(&colors.selection),
    )
}

/// `spreadColumns(width, p)`: two pages only when both remain a comfortable
/// reading measure (1.45 times the column width).
pub fn spread_columns(width: f32, p: &ReaderPreferences) -> usize {
    if p.spread == Spread::Auto && width as f64 >= p.width.pixels() as f64 * 1.45 { 2 } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// tests/epub-preferences.test.ts
    #[test]
    fn sanitizes_stored_reader_preferences() {
        let stored = json!({ "size": 99, "theme": "neon", "font": "iowan", "paragraphs": 1, "justify": "yes" });
        assert_eq!(
            sanitize(&stored),
            ReaderPreferences { size: 30, font: BookFont::Iowan, paragraphs: ParagraphSpacing::Lines(1.), ..ReaderPreferences::default() }
        );
        assert_eq!(sanitize(&Value::Null), ReaderPreferences::default());
        let written = ReaderPreferences { theme: PageTheme::Sepia, ..ReaderPreferences::default() }.to_json();
        assert_eq!(sanitize(&written).theme, PageTheme::Sepia);
        assert_eq!(sanitize(&json!({ "size": 14.5, "paragraphs": 0.5 })).size, 15);
        assert_eq!(sanitize(&json!({ "paragraphs": 0.5 })).paragraphs, ParagraphSpacing::Lines(0.5));
        assert_eq!(sanitize(&json!({ "paragraphs": 2 })).paragraphs, ParagraphSpacing::Book);
        assert_eq!(
            serde_json::to_string(&ReaderPreferences::default().to_json()).unwrap(),
            r#"{"size":19,"theme":"app","font":"charter","width":"medium","lineSpacing":"normal","paragraphs":"book","contrast":"normal","justify":true,"bionic":false,"bionicStrength":"medium","spread":"auto"}"#
        );
    }

    #[test]
    fn uses_two_pages_only_when_both_columns_stay_comfortable() {
        let d = ReaderPreferences::default();
        assert_eq!(spread_columns(900., &d), 1);
        assert_eq!(spread_columns(1200., &d), 2);
        assert_eq!(spread_columns(1100., &ReaderPreferences { width: ColumnWidth::Wide, ..d }), 1);
        assert_eq!(spread_columns(2400., &ReaderPreferences { spread: Spread::Single, ..d }), 1);
    }

    #[test]
    fn overrides_only_the_book_dimensions_the_reader_chose() {
        let colors =
            ReaderColors { bg: "#111".into(), text: "#eee".into(), link: "#99f".into(), selection: "#333".into(), scheme: "dark".into() };
        let d = ReaderPreferences::default();
        let css = book_styles(
            &colors,
            &ReaderPreferences { font: BookFont::Original, paragraphs: ParagraphSpacing::Book, contrast: Contrast::Soft, ..d },
        );
        assert!(css.contains("color-mix(in oklab, #eee 74%, #111)"));
        assert!(!css.contains("font-family"));
        assert!(!css.contains("margin-block"));
        let css = book_styles(&colors, &ReaderPreferences { paragraphs: ParagraphSpacing::Lines(0.), justify: false, ..d });
        let margin = css.find("margin-block: 0 0em").unwrap();
        assert!(css[margin..].contains("text-align: start"));
    }

    #[test]
    fn book_styles_reproduce_the_template_text() {
        let colors =
            ReaderColors { bg: " #111 ".into(), text: "#eee".into(), link: "#99f".into(), selection: "#333".into(), scheme: String::new() };
        let css = book_styles(
            &colors,
            &ReaderPreferences { paragraphs: ParagraphSpacing::Lines(1.5), bionic: true, ..ReaderPreferences::default() },
        );
        let expected = "html { color: color-mix(in oklab, #eee 88%, #111); background: #111; color-scheme: dark; }
    body { font-size: 19px !important; }
    html, body, p, li, blockquote, dd { line-height: 1.65 !important; }
    body, p, li, h1, h2, h3, h4, h5, h6, blockquote, dd, dt, td, th, span, div { color: color-mix(in oklab, #eee 88%, #111) !important; background-color: transparent !important; }
    body, body *:not(code, pre, kbd, samp, tt, svg, svg *) { font-family: Charter, 'Bitstream Charter', 'Sitka Text', Georgia, serif !important; }
    p { margin-block: 0 1.5em !important; }
    p, li, blockquote, dd { text-align: justify; hyphens: auto; -webkit-hyphens: auto; }
    a { color: #99f !important; text-underline-offset: .15em; }
    ::selection { background: #333; }
    img, svg { max-width: 100%; }
    sb-bionic { font-weight: 600; }";
        assert_eq!(css, expected);
    }
}
