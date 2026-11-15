//! A generated book for checks: the content of archive/electron/scripts/epub-fixture.py
//! (three chapters of 24 paragraphs, contents, a stylesheet with a remote
//! `@import`, an SVG image and unsafe markup), with a table and a list.
//! Shared by the engine's tests and the reader's off-screen check.

use std::io::Write;
use std::path::Path;

/// CRC-32 (IEEE), for stored ZIP entries.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// A ZIP of stored entries.
pub fn zip(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let crc = crc32(data);
        let offset = out.len() as u32;
        let header = |sig: u32, central: bool| {
            let mut h = Vec::new();
            h.extend_from_slice(&sig.to_le_bytes());
            if central {
                h.extend_from_slice(&20u16.to_le_bytes());
            }
            h.extend_from_slice(&20u16.to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            h.extend_from_slice(&0u32.to_le_bytes());
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            if central {
                h.extend_from_slice(&[0; 6]);
                h.extend_from_slice(&0u32.to_le_bytes());
                h.extend_from_slice(&offset.to_le_bytes());
            }
            h.extend_from_slice(name.as_bytes());
            h
        };
        out.extend(header(0x04034b50, false));
        out.extend_from_slice(data);
        central.extend(header(0x02014b50, true));
    }
    let start = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x06054b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

const PROSE: &str = "Reading is a conversation with an idea. We pause, return to a sentence, and discover a connection we had not noticed before. A useful note begins with that moment of attention. It gives us a place to follow the question, rather than simply collecting another answer.";

/// Writes the fixture book to `path` (its folder must exist).
pub fn write(path: &Path) -> std::io::Result<()> {
    let names = ["Beginning with attention", "The shape of a question", "Keeping a reading practice"];
    let files = ["one", "two", "three"];
    let mut entries: Vec<(&str, Vec<u8>)> = vec![
        ("mimetype", b"application/epub+zip".to_vec()),
        ("META-INF/container.xml", br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="OEBPS/book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#.to_vec()),
        ("OEBPS/book.opf", br#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">fixture</dc:identifier><dc:title>The Art of Paying Attention</dc:title><dc:language>en</dc:language><dc:creator>Reader test</dc:creator></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="one" href="one.xhtml" media-type="application/xhtml+xml"/><item id="two" href="two.xhtml" media-type="application/xhtml+xml"/><item id="three" href="three.xhtml" media-type="application/xhtml+xml"/><item id="style" href="style.css" media-type="text/css"/><item id="image" href="image.svg" media-type="image/svg+xml"/></manifest><spine><itemref idref="one"/><itemref idref="two"/><itemref idref="three"/></spine></package>"#.to_vec()),
        ("OEBPS/style.css", br#"p { margin: 0 0 1em; } h1 { font-size: 1.8em; line-height: 1.3; margin: 0 0 1.2em; } @import "https://epub-test.invalid/style.css";"#.to_vec()),
        ("OEBPS/image.svg", br##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="40"><rect width="120" height="40" fill="#73daca"/></svg>"##.to_vec()),
    ];
    let nav = format!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head><body><nav epub:type="toc"><ol>{}</ol></nav></body></html>"#,
        files.iter().zip(names).map(|(f, n)| format!(r#"<li><a href="{f}.xhtml">{n}</a></li>"#)).collect::<String>()
    );
    entries.push(("OEBPS/nav.xhtml", nav.into_bytes()));
    let security = r#"<script>parent.__epubExecuted=true;fetch('https://epub-test.invalid/script')</script><img src="https://epub-test.invalid/pixel" onerror="parent.__epubExecuted=true"/><iframe src="https://epub-test.invalid/frame"></iframe><form action="https://epub-test.invalid/form"><input name="x"/></form>"#;
    let chapters: Vec<(String, Vec<u8>)> = files
        .iter()
        .zip(names)
        .enumerate()
        .map(|(index, (file, name))| {
            let body = format!(
                r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>{name}</title><link rel="stylesheet" href="style.css"/></head><body><h1>{name}</h1><p id="start">Chapter {} begins here.</p>{}<table><tr><td>Cell one</td><td>Cell two</td></tr></table><ul><li>First item</li><li>Second <em>item</em></li></ul><img src="image.svg"/><p><a href="two.xhtml">Continue to chapter two</a></p>{security}</body></html>"#,
                index + 1,
                (0..24).map(|_| format!("<p>{PROSE}</p>")).collect::<String>()
            );
            (format!("OEBPS/{file}.xhtml"), body.into_bytes())
        })
        .collect();
    for (name, body) in &chapters {
        entries.push((name.as_str(), body.clone()));
    }
    std::fs::File::create(path)?.write_all(&zip(&entries))
}

/// The container and a package for the other generated books.
fn book(opf: String, mut files: Vec<(String, Vec<u8>)>) -> Vec<u8> {
    let mut entries: Vec<(String, Vec<u8>)> = vec![
        ("mimetype".into(), b"application/epub+zip".to_vec()),
        ("META-INF/container.xml".into(), br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="OEBPS/book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#.to_vec()),
        ("OEBPS/book.opf".into(), opf.into_bytes()),
    ];
    entries.append(&mut files);
    let borrowed: Vec<(&str, Vec<u8>)> = entries.iter().map(|(name, data)| (name.as_str(), data.clone())).collect();
    zip(&borrowed)
}

fn package(
    id: &str,
    title: &str,
    language: &str,
    meta: &str,
    items: &[(&str, &str, &str)],
    spine_attrs: &str,
    itemrefs: &[(&str, &str)],
) -> String {
    let manifest: String = items
        .iter()
        .map(|(id, href, kind)| {
            format!(r#"<item id="{id}" href="{href}" media-type="{kind}"{}/>"#, if *id == "nav" { r#" properties="nav""# } else { "" })
        })
        .collect();
    let spine: String = itemrefs
        .iter()
        .map(|(id, properties)| {
            if properties.is_empty() {
                format!(r#"<itemref idref="{id}"/>"#)
            } else {
                format!(r#"<itemref idref="{id}" properties="{properties}"/>"#)
            }
        })
        .collect();
    format!(
        r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id" prefix="rendition: http://www.idpf.org/vocab/rendition/#"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">{id}</dc:identifier><dc:title>{title}</dc:title><dc:language>{language}</dc:language>{meta}</metadata><manifest>{manifest}</manifest><spine{spine_attrs}>{spine}</spine></package>"#
    )
}

fn nav(entries: &[(&str, &str)]) -> Vec<u8> {
    format!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head><body><nav epub:type="toc"><ol>{}</ol></nav></body></html>"#,
        entries.iter().map(|(href, name)| format!(r#"<li><a href="{href}">{name}</a></li>"#)).collect::<String>()
    )
    .into_bytes()
}

const ARABIC: &str = "القراءة حوار مع فكرة. نتوقف، ونعود إلى جملة، ونكتشف صلة لم نلاحظها من قبل. تبدأ الملاحظة المفيدة بلحظة الانتباه هذه، فهي تمنحنا مكانًا نتتبع فيه السؤال بدلًا من جمع إجابة أخرى.";

/// Writes one of the generated books for the harder cases:
/// - `rtl`: Arabic, `page-progression-direction="rtl"`, two chapters;
/// - `fixed`: seven fixed-layout pages (600 × 800) in spreads, the first on
///   the right, one centred;
/// - `fixed-rtl`: the same, read right to left;
/// - `large`: ten chapters of 400 paragraphs;
/// - `breaks`: one file of three chapters, each heading breaking the page
///   as books do (`page-break-before` in the stylesheet, `break-before:
///   column` inline), with long words to hyphenate.
pub fn write_kind(path: &Path, kind: &str) -> std::io::Result<()> {
    let data = match kind {
        "rtl" => {
            let chapter = |n: usize| {
                format!(
                    r#"<html xmlns="http://www.w3.org/1999/xhtml" lang="ar" dir="rtl"><head><title>الفصل {n}</title></head><body><h1>الفصل {n}</h1>{}</body></html>"#,
                    (0..30).map(|_| format!("<p>{ARABIC}</p>")).collect::<String>()
                )
            };
            book(
                package(
                    "rtl",
                    "كتاب الانتباه",
                    "ar",
                    "",
                    &[
                        ("nav", "nav.xhtml", "application/xhtml+xml"),
                        ("one", "one.xhtml", "application/xhtml+xml"),
                        ("two", "two.xhtml", "application/xhtml+xml"),
                    ],
                    r#" page-progression-direction="rtl""#,
                    &[("one", ""), ("two", "")],
                ),
                vec![
                    ("OEBPS/nav.xhtml".into(), nav(&[("one.xhtml", "الفصل 1"), ("two.xhtml", "الفصل 2")])),
                    ("OEBPS/one.xhtml".into(), chapter(1).into_bytes()),
                    ("OEBPS/two.xhtml".into(), chapter(2).into_bytes()),
                ],
            )
        }
        "fixed" | "fixed-rtl" => {
            let rtl = kind == "fixed-rtl";
            let colors = ["#e0af68", "#9ece6a", "#7aa2f7", "#bb9af7", "#f7768e", "#73daca", "#ff9e64"];
            let mut items = vec![("nav", "nav.xhtml", "application/xhtml+xml")];
            let ids: Vec<String> = (1..=7).map(|n| format!("p{n}")).collect();
            let hrefs: Vec<String> = (1..=7).map(|n| format!("p{n}.xhtml")).collect();
            for (id, href) in ids.iter().zip(&hrefs) {
                items.push((id.as_str(), href.as_str(), "application/xhtml+xml"));
            }
            // The fourth page is a centred plate.
            let itemrefs: Vec<(&str, &str)> =
                ids.iter().enumerate().map(|(i, id)| (id.as_str(), if i == 3 { "rendition:page-spread-center" } else { "" })).collect();
            let files = (1..=7)
                .map(|n| {
                    let page = format!(
                        r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Page {n}</title><meta name="viewport" content="width=600, height=800"/><style>html, body {{ margin: 0; width: 600px; height: 800px; }} body {{ background: {}; font: 120px/800px Georgia, serif; text-align: center; color: #1a1b26; }}</style></head><body>{n}</body></html>"#,
                        colors[n - 1]
                    );
                    (format!("OEBPS/p{n}.xhtml"), page.into_bytes())
                })
                .chain(std::iter::once(("OEBPS/nav.xhtml".to_owned(), nav(&[("p1.xhtml", "Page 1"), ("p4.xhtml", "Plate")]))))
                .collect();
            book(
                package(
                    kind,
                    "Fixed pages",
                    "en",
                    r#"<meta property="rendition:layout">pre-paginated</meta><meta property="rendition:spread">auto</meta>"#,
                    &items,
                    if rtl { r#" page-progression-direction="rtl""# } else { "" },
                    &itemrefs,
                ),
                files,
            )
        }
        "breaks" => {
            let words = "Extraordinary circumstances notwithstanding, the consideration of understanding requires uncharacteristically conscientious collaboration.";
            let chapter = |n: usize, attribute: &str| {
                format!(r#"<h2{attribute}>Chapter {n}</h2>{}"#, (0..4).map(|_| format!("<p>{words} {PROSE}</p>")).collect::<String>())
            };
            let body = format!(
                r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Breaks</title><link rel="stylesheet" href="style.css"/></head><body>{}{}{}</body></html>"#,
                chapter(1, ""),
                chapter(2, ""),
                chapter(3, r#" class="inline" style="break-before: column""#)
            );
            book(
                package(
                    "breaks",
                    "Breaks and Hyphens",
                    "en",
                    "",
                    &[
                        ("nav", "nav.xhtml", "application/xhtml+xml"),
                        ("one", "one.xhtml", "application/xhtml+xml"),
                        ("style", "style.css", "text/css"),
                    ],
                    "",
                    &[("one", "")],
                ),
                vec![
                    ("OEBPS/nav.xhtml".into(), nav(&[("one.xhtml", "Chapters")])),
                    ("OEBPS/one.xhtml".into(), body.into_bytes()),
                    ("OEBPS/style.css".into(), b"h2 { page-break-before: always; } h2.inline { page-break-before: auto; }".to_vec()),
                ],
            )
        }
        "large" => {
            // Long chapters: ten of 400 paragraphs each.
            let mut items = vec![("nav", "nav.xhtml", "application/xhtml+xml")];
            let ids: Vec<String> = (1..=10).map(|n| format!("c{n}")).collect();
            let hrefs: Vec<String> = (1..=10).map(|n| format!("c{n}.xhtml")).collect();
            for (id, href) in ids.iter().zip(&hrefs) {
                items.push((id.as_str(), href.as_str(), "application/xhtml+xml"));
            }
            let itemrefs: Vec<(&str, &str)> = ids.iter().map(|id| (id.as_str(), "")).collect();
            let toc: Vec<(String, String)> = (1..=10).map(|n| (format!("c{n}.xhtml"), format!("Chapter {n}"))).collect();
            let toc_refs: Vec<(&str, &str)> = toc.iter().map(|(h, n)| (h.as_str(), n.as_str())).collect();
            let mut files: Vec<(String, Vec<u8>)> = (1..=10)
                .map(|n| {
                    let body = format!(
                        r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Chapter {n}</title></head><body><h1>Chapter {n}</h1>{}</body></html>"#,
                        (0..400).map(|j| format!("<p>{j}. {PROSE} <em>{}</em></p>", &PROSE[..60])).collect::<String>()
                    );
                    (format!("OEBPS/c{n}.xhtml"), body.into_bytes())
                })
                .collect();
            files.push(("OEBPS/nav.xhtml".into(), nav(&toc_refs)));
            book(package("large", "A Large Book", "en", "", &items, "", &itemrefs), files)
        }
        _ => return Err(std::io::Error::other(format!("no generated book {kind}"))),
    };
    std::fs::File::create(path)?.write_all(&data)
}
