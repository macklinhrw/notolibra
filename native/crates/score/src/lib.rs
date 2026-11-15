//! Sheet music for notes (docs/sheet-music.md): a fenced `lilypond` block
//! read with the app's own parser (a documented subset of LilyPond; none of
//! LilyPond's GPL code) into a timed [`model::Score`], written as MEI
//! ([`mei`]) and engraved by Verovio ([`verovio`], LGPL-3.0, its own shared
//! library), and MusicXML files engraved directly. Output is SVG in the
//! note's colours, at a width that fits the note's column.

pub mod edit;
pub mod files;
pub mod frac;
pub mod geometry;
pub mod instruments;
pub mod lilypond;
pub mod mei;
pub mod midi;
pub mod model;
pub mod perform;
pub mod pigments;
#[cfg(target_os = "macos")]
pub mod playback;
pub mod verovio;
pub mod write;

/// The longest snippet engraved.
pub const MAX_CHARS: usize = 50_000;
/// Pages of an embedded score engraved at most.
pub const MAX_PAGES: usize = 12;
/// Verovio's scale (percent): a staff space of about 7 px, for 16 px text.
pub const SCALE: f32 = 40.;

/// The note's colours, as `#rrggbb`.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct Palette {
    pub text: String,
}

/// Engraved music: one SVG (pages stacked) and its size in pixels.
#[derive(Clone, Debug)]
pub struct Engraving {
    pub svg: String,
    pub width: f32,
    pub height: f32,
    pub pages: usize,
}

/// Reads a snippet into a score, or says what isn't supported and where.
pub fn read_lilypond(source: &str) -> Result<model::Score, String> {
    if source.chars().count() > MAX_CHARS {
        return Err(format!("This music is longer than {MAX_CHARS} characters."));
    }
    let file = lilypond::parse::parse(source).map_err(|e| e.describe(source))?;
    let music = lilypond::resolve::resolve(&file).map_err(|e| e.describe(source))?;
    model::build(file.header.clone(), &music).map_err(|e| e.describe(source))
}

/// A snippet as MEI.
pub fn lilypond_to_mei(source: &str) -> Result<String, String> {
    read_lilypond(source).map(|score| mei::write(&score))
}

fn options(width: f32, header: bool, braces: bool) -> serde_json::Value {
    options_at(width, header, braces, SCALE)
}

fn options_at(width: f32, header: bool, braces: bool, scale: f32) -> serde_json::Value {
    // Verovio's page sizes are in tenths of a pixel at scale 100.
    let page_width = (width.max(120.) * 100. / scale).round() as i64;
    serde_json::json!({
        "scale": scale,
        "pageWidth": page_width,
        "pageHeight": 60000,
        "adjustPageHeight": true,
        "adjustPageWidth": false,
        "breaks": "auto",
        "header": if header { "encoded" } else { "none" },
        "footer": "none",
        // Room for a brace or bracket left of the staves.
        "pageMarginLeft": if braces { 45 } else { 10 },
        "pageMarginRight": 10,
        "pageMarginTop": 20,
        "pageMarginBottom": 10,
        "spacingSystem": 8,
        "svgRemoveXlink": true,
        "mmOutput": false,
        "svgBoundingBoxes": false,
    })
}

/// Engraves a snippet `width` pixels wide.
pub fn engrave_lilypond(source: &str, palette: &Palette, width: f32) -> Result<Engraving, String> {
    let score = read_lilypond(source)?;
    engrave_score(&score, palette, width).map(|(engraving, _)| engraving)
}

/// Engraves a score `width` pixels wide, with where its bars and notes are
/// (for the score editor).
pub fn engrave_score(score: &model::Score, palette: &Palette, width: f32) -> Result<(Engraving, geometry::Geometry), String> {
    engrave_score_at(score, palette, width, SCALE)
}

/// [`engrave_score`] at a Verovio scale (percent; [`SCALE`] in notes).
pub fn engrave_score_at(
    score: &model::Score,
    palette: &Palette,
    width: f32,
    scale: f32,
) -> Result<(Engraving, geometry::Geometry), String> {
    let header = score.header("title").is_some() || score.header("composer").is_some();
    let mei = mei::write(score);
    let drawn = verovio::draw(verovio::Request {
        input: verovio::Input::Mei(mei),
        options: options_at(width, header, !score.groups.is_empty(), scale),
        max_pages: MAX_PAGES,
        midi: false,
    })?;
    let engraving = stack(&drawn.pages, palette);
    let geometry = if drawn.pages.len() == 1 { geometry::Geometry::read(&engraving.svg) } else { geometry::Geometry::default() };
    Ok((engraving, geometry))
}

/// Engraves a MusicXML file (`.musicxml`, `.xml`, or compressed `.mxl`).
pub fn engrave_musicxml(bytes: &[u8], palette: &Palette, width: f32) -> Result<Engraving, String> {
    let input = if bytes.starts_with(b"PK") {
        verovio::Input::Mxl(bytes.to_vec())
    } else {
        verovio::Input::MusicXml(String::from_utf8_lossy(bytes).into_owned())
    };
    let mut options = options(width, true, true);
    options["header"] = "auto".into();
    // Room for the title Verovio sets above the first system.
    options["pageMarginTop"] = 120.into();
    let drawn = verovio::draw(verovio::Request { input, options, max_pages: MAX_PAGES, midi: false })?;
    // Verovio draws an empty page for a file it can't make sense of.
    if !drawn.pages.iter().any(|page| page.contains("class=\"staff\"")) {
        return Err("This file has no music Verovio can read.".into());
    }
    Ok(stack(&drawn.pages, palette))
}

/// A root `<svg>` attribute in pixels.
fn size_attr(svg: &str, name: &str) -> f32 {
    let head = &svg[..svg.find('>').unwrap_or(svg.len())];
    let needle = format!(" {name}=\"");
    head.find(&needle).and_then(|i| head[i + needle.len()..].split(['"', 'p']).next()).and_then(|v| v.parse().ok()).unwrap_or(0.)
}

/// Recolours each page and stacks them in one SVG.
fn stack(pages: &[String], palette: &Palette) -> Engraving {
    let colour = &palette.text;
    let recolour = |page: &str| {
        symbol_font(&plain_text_glyphs(&tidy_text(&page.replace("color=\"black\"", &format!("color=\"{colour}\" fill=\"{colour}\"")))))
    };
    if pages.len() == 1 {
        let svg = recolour(&pages[0]);
        let (width, height) = (size_attr(&svg, "width"), size_attr(&svg, "height"));
        return Engraving { svg, width, height, pages: 1 };
    }
    let mut width: f32 = 0.;
    let mut y: f32 = 0.;
    let mut inner = String::new();
    for page in pages {
        let svg = recolour(page);
        let (w, h) = (size_attr(&svg, "width"), size_attr(&svg, "height"));
        width = width.max(w);
        // Each page as a nested <svg> at its offset.
        inner.push_str(&svg.replacen("<svg ", &format!("<svg y=\"{y}\" "), 1));
        y += h + 16.;
    }
    let height = (y - 16.).max(0.);
    let svg = format!(
        "<svg width=\"{width}px\" height=\"{height}px\" version=\"1.1\" xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\">{inner}</svg>"
    );
    Engraving { svg, width, height, pages: pages.len() }
}

/// A font with Unicode's note symbols: gpui's SVG renderer doesn't fall
/// back to one by itself.
pub const SYMBOL_FONT: &str = "Apple Symbols";

/// A note value as a Unicode symbol (`log` 2 is a quarter: ♩).
pub fn note_symbol(log: i32) -> &'static str {
    match log {
        i32::MIN..=-1 => "\u{1D15C}",
        0 => "\u{1D15D}",
        1 => "\u{1D15E}",
        2 => "\u{2669}",
        3 => "\u{266A}",
        _ => "\u{1D161}",
    }
}

/// gpui's SVG renderer (usvg) misplaces centred text whose `<text>` is
/// 0px with sized `<tspan>`s inside, and Verovio's `<title>` labels inside
/// text: titles lost their first words. Both go.
fn tidy_text(svg: &str) -> String {
    let mut out = svg.replace("<text font-size=\"0px\">", "<text>").replace("<text font-size=\"0px\" ", "<text ");
    while let Some(start) = out.find("<title class=\"labelAttr\">") {
        let Some(end) = out[start..].find("</title>") else { break };
        out.replace_range(start..start + end + "</title>".len(), "");
    }
    out
}

/// Note symbols in text (metronome marks) in [`SYMBOL_FONT`].
fn symbol_font(svg: &str) -> String {
    let mut out = svg.to_owned();
    for symbol in ["\u{1D15C}", "\u{1D15D}", "\u{1D15E}", "\u{2669}", "\u{266A}", "\u{1D161}"] {
        if out.contains(symbol) {
            out = out.replace(&format!(">{symbol}"), &format!("><tspan font-family=\"{SYMBOL_FONT}\">{symbol}</tspan>"));
        }
    }
    out
}

/// Verovio writes text-size music glyphs (metronome marks in MusicXML) in
/// its Leipzig web font, which gpui's SVG renderer doesn't have: they
/// become Unicode note symbols in the surrounding text's font and size.
fn plain_text_glyphs(svg: &str) -> String {
    const OPEN: &str = "<tspan font-family=\"Leipzig\"";
    if !svg.contains(OPEN) {
        return svg.to_owned();
    }
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(start) = rest.find(OPEN) {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        let Some(close) = after.find('>') else { break };
        let Some(end) = after.find("</tspan>") else { break };
        // Verovio sets these glyphs at 16/9 of the text's size.
        let size = after[..close].split("font-size=\"").nth(1).and_then(|v| v.split("px").next()).and_then(|v| v.parse::<f32>().ok());
        match size {
            Some(size) => out.push_str(&format!("<tspan font-size=\"{}px\">", (size * 9. / 16.).round())),
            None => out.push_str("<tspan>"),
        }
        for c in after[close + 1..end].chars() {
            match c as u32 {
                0xECA0..=0xECA1 => out.push_str(note_symbol(-1)),
                0xECA2 => out.push_str(note_symbol(0)),
                0xECA3..=0xECA4 => out.push_str(note_symbol(1)),
                0xECA5..=0xECA6 => out.push_str(note_symbol(2)),
                0xECA7..=0xECA8 => out.push_str(note_symbol(3)),
                0xECA9..=0xECB6 => out.push_str(note_symbol(4)),
                0xECB7 => out.push('.'),
                0xE000..=0xF8FF => {}
                _ => out.push(c),
            }
        }
        out.push_str("</tspan>");
        rest = &after[end + "</tspan>".len()..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn text_glyphs() {
        let svg =
            "<text><tspan font-size=\"405px\">Allegro </tspan><tspan font-family=\"Leipzig\" font-size=\"720px\">\u{ECA5}</tspan></text>";
        assert_eq!(
            super::plain_text_glyphs(svg),
            "<text><tspan font-size=\"405px\">Allegro </tspan><tspan font-size=\"405px\">\u{2669}</tspan></text>"
        );
    }
}
