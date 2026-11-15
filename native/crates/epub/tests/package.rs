//! The package document (vendor/epub.js) over synthetic EPUBs.

mod common;

use common::{CONTAINER, ZipEntry, chapter, zip};
use epub::archive::Archive;
use epub::cfi::{self, Cfi};
use epub::package::{Package, TocItem};

fn parse(entries: Vec<ZipEntry>) -> Result<Package, String> {
    let archive = Archive::open(zip(&entries))?;
    Package::parse(&mut |name: &str| archive.read_raw(name))
}

const OPF3: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid" xml:lang="en" prefix="ibooks: http://vocabulary.itunes.apple.com/rdf/ibooks/vocabulary-extensions-1.0/">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="uid">urn:uuid:0123abcd-4567-89ab-cdef-0123456789ab</dc:identifier>
    <dc:title id="t1">  Letters   from a Stoic </dc:title>
    <meta refines="#t1" property="title-type">main</meta>
    <dc:title id="t2">Epistulae</dc:title>
    <dc:creator id="c1">Seneca</dc:creator>
    <meta refines="#c1" property="role" scheme="marc:relators">aut</meta>
    <meta refines="#c1" property="file-as">Seneca, Lucius Annaeus</meta>
    <dc:creator id="c2">Robin Campbell</dc:creator>
    <meta refines="#c2" property="role" scheme="marc:relators">trl</meta>
    <dc:contributor>Second Author</dc:contributor>
    <dc:language>en</dc:language>
    <dc:language>la</dc:language>
    <dc:publisher>Penguin</dc:publisher>
    <meta property="rendition:layout">reflowable</meta>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="cover" href="Images/cover%20art.jpg" media-type="image/jpeg" properties="cover-image"/>
    <item id="c1" href="Text/one.xhtml" media-type="application/xhtml+xml"/>
    <item id="c2" href="Text/two%20words.xhtml" media-type="application/xhtml+xml"/>
    <item id="notes" href="Text/notes.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine page-progression-direction="ltr">
    <itemref idref="c1" id="r1" properties="rendition:page-spread-right"/>
    <itemref idref="c2"/>
    <itemref idref="missing"/>
    <itemref idref="notes" linear="no"/>
  </spine>
</package>"##;

const NAV: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Nav</title></head><body>
<nav epub:type="toc"><h1>Contents</h1><ol>
  <li><a href="Text/one.xhtml">One
     </a><ol><li><a href="Text/one.xhtml#s1">One, part 1</a></li></ol></li>
  <li><a href="Text/two%20words.xhtml#p2">Two</a></li>
  <li><span title="Heading only"></span></li>
</ol></nav>
<nav epub:type="page-list"><ol><li><a href="Text/one.xhtml#page1">1</a></li></ol></nav>
<nav epub:type="landmarks"><ol><li><a epub:type="bodymatter" href="Text/one.xhtml">Start</a></li></ol></nav>
</body></html>"#;

fn epub3() -> Vec<ZipEntry> {
    vec![
        ZipEntry::new("mimetype", "application/epub+zip").stored(),
        ZipEntry::new("META-INF/container.xml", CONTAINER),
        ZipEntry::new("OEBPS/content.opf", OPF3),
        ZipEntry::new("OEBPS/nav.xhtml", NAV),
        ZipEntry::new("OEBPS/Text/one.xhtml", chapter("One", r#"<p id="s1">Hello</p>"#)),
        ZipEntry::new("OEBPS/Text/two words.xhtml", chapter("Two", r#"<p id="p2">World</p>"#)),
        ZipEntry::new("OEBPS/Text/notes.xhtml", chapter("Notes", "<p>n</p>")),
        ZipEntry::new(
            "META-INF/com.apple.ibooks.display-options.xml",
            r#"<display_options><platform name="*"><option name="fixed-layout">true</option></platform></display_options>"#,
        ),
    ]
}

fn labels(items: &[TocItem]) -> Vec<(String, Option<String>, usize)> {
    items.iter().map(|item| (item.label.clone(), item.href.clone(), item.subitems.len())).collect()
}

#[test]
fn reads_an_epub3_package() {
    let package = parse(epub3()).unwrap();
    assert_eq!(package.opf_path, "OEBPS/content.opf");
    assert_eq!(package.title, "Letters from a Stoic");
    assert_eq!(package.author, "Seneca");
    assert_eq!(
        package.contributors.iter().map(|c| (c.name.as_str(), c.keys.join("+"))).collect::<Vec<_>>(),
        [("Seneca", "author".into()), ("Robin Campbell", "translator".into()), ("Second Author", "contributor".into())]
    );
    assert_eq!(package.contributors[0].sort_as.as_deref(), Some("Seneca, Lucius Annaeus"));
    assert_eq!(package.language.as_deref(), Some("en"));
    assert_eq!(package.identifier, "urn:uuid:0123abcd-4567-89ab-cdef-0123456789ab");
    assert_eq!(package.publisher, "Penguin");
    assert_eq!(package.cover, Some(("OEBPS/Images/cover art.jpg".into(), "image/jpeg".into())));
    assert_eq!(package.dir.as_deref(), Some("ltr"));
    // The iBooks options only apply without a rendition layout.
    assert_eq!(package.layout.as_deref(), Some("reflowable"));
    assert!(!package.fixed_layout);
    let sections: Vec<_> = package
        .sections
        .iter()
        .map(|s| (s.href.as_str(), s.cfi.as_str(), s.linear.as_deref(), s.page_spread.as_deref(), s.spine_index))
        .collect();
    assert_eq!(
        sections,
        [
            ("OEBPS/Text/one.xhtml", "epubcfi(/6/2[r1])", None, Some("right"), 0),
            ("OEBPS/Text/two words.xhtml", "epubcfi(/6/4)", None, None, 1),
            ("OEBPS/Text/notes.xhtml", "epubcfi(/6/8)", Some("no"), None, 3),
        ]
    );
    assert_eq!(package.spine.len(), 4);
    assert_eq!(
        labels(&package.toc),
        [
            ("One".into(), Some("OEBPS/Text/one.xhtml".into()), 1),
            ("Two".into(), Some("OEBPS/Text/two words.xhtml#p2".into()), 0),
            ("Heading only".into(), None, 0)
        ]
    );
    assert_eq!(package.toc[0].subitems[0].href.as_deref(), Some("OEBPS/Text/one.xhtml#s1"));
    assert_eq!(labels(&package.page_list), [("1".into(), Some("OEBPS/Text/one.xhtml#page1".into()), 0)]);
    assert_eq!(package.landmarks[0].types, ["bodymatter"]);
    assert_eq!(package.manifest_item("OEBPS/Text/two words.xhtml").and_then(|item| item.id.as_deref()), Some("c2"));

    // resolveHref and resolveCFI give spine indices.
    assert_eq!(package.resolve_href("OEBPS/Text/two%20words.xhtml#p2"), Some((1, Some("p2".into()))));
    assert_eq!(package.resolve_href("OEBPS/Text/one.xhtml"), Some((0, None)));
    assert_eq!(package.resolve_href("OEBPS/nav.xhtml"), None);
    assert_eq!(package.resolve_href("OEBPS/%zz"), None);
    let (index, local) = package.resolve_cfi("epubcfi(/6/4!/4/2/1:3)").unwrap();
    assert_eq!((index, local.to_string()), (1, "epubcfi(/4/2/1:3)".into()));
    let (index, local) = package.resolve_cfi("epubcfi(/6/2[r1]!/4,/2/1:0,/2/1:5)").unwrap();
    assert_eq!(index, 0);
    assert!(matches!(&local, Cfi::Range { parent, .. } if parent.len() == 1));
    // The id assertion is retried away: the path wins.
    assert_eq!(package.resolve_cfi("epubcfi(/6/4[r1]!/4)").map(|r| r.0), Some(1));
    assert_eq!(package.resolve_cfi("epubcfi(/6/40!/4)"), None);
    // A local CFI resolves in its section, as view.js's anchor does.
    let text = String::from_utf8(Archive::open(zip(&epub3())).unwrap().read("OEBPS/Text/one.xhtml").unwrap().unwrap()).unwrap();
    let doc = roxmltree::Document::parse(&text).unwrap();
    let (start, _) = cfi::to_range(&cfi::XmlDom(&doc), &package.resolve_cfi("epubcfi(/6/2!/4/2/1:3)").unwrap().1).unwrap();
    assert_eq!((start.node.text(), start.offset), (Some("Hello"), 3));
    assert_eq!(Package::split_toc_href(Some("a.xhtml#b#c")), (Some("a.xhtml".into()), Some("b".into())));
}

#[test]
fn display_options_and_fixed_layout() {
    let entries: Vec<ZipEntry> = epub3()
        .into_iter()
        .map(|e| {
            if e.name == "OEBPS/content.opf" {
                ZipEntry::new(&e.name, OPF3.replace(r#"<meta property="rendition:layout">reflowable</meta>"#, ""))
            } else {
                e
            }
        })
        .collect();
    let package = parse(entries.clone()).unwrap();
    assert_eq!(package.layout.as_deref(), Some("pre-paginated"));
    assert!(package.fixed_layout);
    let spread: Vec<ZipEntry> = entries
        .into_iter()
        .map(|e| {
            if e.name.ends_with("display-options.xml") {
                ZipEntry::new(&e.name, r#"<display_options><option name="open-to-spread">false</option></display_options>"#)
            } else {
                e
            }
        })
        .map(|e| {
            if e.name == "OEBPS/content.opf" {
                ZipEntry::new(&e.name, OPF3.replace(r#" properties="rendition:page-spread-right""#, ""))
            } else {
                e
            }
        })
        .collect();
    assert_eq!(parse(spread).unwrap().sections[0].page_spread.as_deref(), Some("right"));
    let layout = OPF3.replace("rendition:layout\">reflowable", "rendition:Layout\">pre-paginated");
    let entries: Vec<ZipEntry> =
        epub3().into_iter().map(|e| if e.name == "OEBPS/content.opf" { ZipEntry::new(&e.name, layout.clone()) } else { e }).collect();
    assert!(parse(entries).unwrap().fixed_layout);
}

const OPF2: &str = r#"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="2.0" unique-identifier="bookid">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf">
    <dc:title>Meditations</dc:title>
    <dc:creator opf:role="aut" opf:file-as="Aurelius, Marcus">Marcus Aurelius</dc:creator>
    <dc:creator opf:role="pbl">Gutenberg</dc:creator>
    <dc:identifier id="bookid">abc</dc:identifier>
    <meta name="cover" content="cover-img"/>
  </metadata>
  <manifest>
    <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
    <item id="cover-img" href="cover.png" media-type="image/png"/>
    <item id="one" href="one.html" media-type="application/xhtml+xml"/>
  </manifest>
  <spine toc="ncx"><itemref idref="one"/></spine>
  <guide><reference type="text cover" title="Start" href="one.html#top"/></guide>
</package>"#;

const NCX: &str = r#"<?xml version="1.0"?>
<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1"><navMap>
  <navPoint id="n1"><navLabel><text>Book I</text></navLabel><content src="one.html"/>
    <navPoint id="n2"><navLabel><text>Section  1</text></navLabel><content src="one.html#s1"/></navPoint>
  </navPoint>
</navMap><pageList><pageTarget><navLabel><text>i</text></navLabel><content src="one.html#p1"/></pageTarget></pageList></ncx>"#;

fn epub2(opf: &str, ncx: &str) -> Vec<ZipEntry> {
    vec![
        ZipEntry::new("META-INF/container.xml", CONTAINER),
        ZipEntry::new("OEBPS/content.opf", opf),
        ZipEntry::new("OEBPS/toc.ncx", ncx),
        ZipEntry::new("OEBPS/one.html", chapter("One", "<p>x</p>")),
    ]
}

#[test]
fn reads_an_epub2_package_with_ncx_and_guide() {
    let package = parse(epub2(OPF2, NCX)).unwrap();
    assert_eq!(
        (package.title.as_str(), package.author.as_str(), package.publisher.as_str()),
        ("Meditations", "Marcus Aurelius", "Gutenberg")
    );
    assert_eq!(package.contributors[0].sort_as.as_deref(), Some("Aurelius, Marcus"));
    assert_eq!(package.cover, Some(("OEBPS/cover.png".into(), "image/png".into())));
    assert_eq!(labels(&package.toc), [("Book I".into(), Some("OEBPS/one.html".into()), 1)]);
    assert_eq!(package.toc[0].subitems[0].label, "Section 1");
    assert_eq!(labels(&package.page_list), [("i".into(), Some("OEBPS/one.html#p1".into()), 0)]);
    // Landmarks fall back to the guide.
    assert_eq!(package.landmarks[0].types, ["text", "cover"]);
    assert_eq!(package.landmarks[0].href.as_deref(), Some("OEBPS/one.html#top"));
    // A navPoint without content makes the NCX unreadable (only logged).
    let broken = NCX.replace(r#"<content src="one.html#s1"/>"#, "");
    assert!(parse(epub2(OPF2, &broken)).unwrap().toc.is_empty());
    // The guide cover is the last resort.
    let guide =
        OPF2.replace(r#"<meta name="cover" content="cover-img"/>"#, "").replace("text cover", "cover").replace("one.html#top", "cover.png");
    assert_eq!(parse(epub2(&guide, NCX)).unwrap().cover.map(|c| c.0), Some("OEBPS/cover.png".into()));
}

#[test]
fn errors_carry_the_javascript_messages() {
    let container = || ZipEntry::new("META-INF/container.xml", CONTAINER);
    let with_opf = |opf: &str| vec![container(), ZipEntry::new("OEBPS/content.opf", opf), ZipEntry::new("OEBPS/one.html", "x")];
    assert_eq!(parse(vec![ZipEntry::new("META-INF/container.xml", "")]).err().as_deref(), Some("Failed to load container file"));
    assert_eq!(
        parse(vec![ZipEntry::new("META-INF/container.xml", "<container/>")]).err().as_deref(),
        Some("No package document defined in container")
    );
    assert_eq!(parse(vec![container()]).err().as_deref(), Some("Failed to load package document"));
    assert!(parse(with_opf("<package>")).err().unwrap().starts_with("XML parsing error: OEBPS/content.opf\n"));
    let empty_spine = OPF2.replace(r#"<itemref idref="one"/>"#, "");
    assert_eq!(
        parse(with_opf(&empty_spine)).err().as_deref(),
        Some("Cannot destructure property 'parentNode' of 'elements[0]' as it is undefined.")
    );
    let unknown = OPF2.replace(r#"idref="one""#, r#"idref="nope""#);
    assert_eq!(parse(with_opf(&unknown)).err().as_deref(), Some("This EPUB has no readable chapters."));
    let no_metadata = r#"<package xmlns="http://www.idpf.org/2007/opf"><manifest><item id="a" href="one.html" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="a"/></spine></package>"#;
    assert_eq!(parse(with_opf(no_metadata)).err().as_deref(), Some("Cannot read properties of undefined (reading 'children')"));
    let no_dc = no_metadata.replace("<manifest>", "<metadata/><manifest>");
    assert_eq!(parse(with_opf(&no_dc)).err().as_deref(), Some("Object.groupBy called on null or undefined"));
    let no_spine = r#"<package xmlns="http://www.idpf.org/2007/opf"><metadata/><manifest/></package>"#;
    assert_eq!(parse(with_opf(no_spine)).err().as_deref(), Some("Cannot read properties of undefined (reading 'children')"));
    let mut bad_encryption = epub2(OPF2, NCX);
    bad_encryption.push(ZipEntry::new("META-INF/encryption.xml", "<encryption"));
    assert!(parse(bad_encryption).err().unwrap().starts_with("XML parsing error: META-INF/encryption.xml"));
    let cycle = OPF2.replace(
        "<dc:title>Meditations</dc:title>",
        r##"<dc:title id="t">M</dc:title><meta id="m" refines="#m" property="x">y</meta><meta refines="#t" id="m2" property="z">w</meta>"##,
    );
    assert_eq!(parse(with_opf(&cycle.replace("id=\"m2\"", "id=\"m\""))).err().as_deref(), Some("Maximum call stack size exceeded"));
}
