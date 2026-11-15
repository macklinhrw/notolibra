//! foliate-js's CFI suite (tests/epubcfi-tests.js at revision
//! 78914aef4466eb960965702401634c2cb348e9b1, MIT), with roxmltree as the
//! test DOM, plus the app's injected-tag transparency.

use epub::cfi::{self, Boundary, Cfi, Dom, Filter, NodeType, XmlDom};
use roxmltree::{Document, Node};
use std::cmp::Ordering;

/// [`XmlDom`] with the suite's class-based filter: `.reject` and `.skip`
/// (or `.SKIP`) elements.
struct Filtered<'a, 'i> {
    dom: XmlDom<'a, 'i>,
    reject: Option<&'static str>,
    skip: &'static str,
}

impl<'a, 'i> Dom for Filtered<'a, 'i> {
    type Node = Node<'a, 'i>;
    fn document_element(&self) -> Self::Node {
        self.dom.document_element()
    }
    fn parent(&self, node: Self::Node) -> Option<Self::Node> {
        self.dom.parent(node)
    }
    fn child_nodes(&self, node: Self::Node) -> Vec<Self::Node> {
        self.dom.child_nodes(node)
    }
    fn node_type(&self, node: Self::Node) -> NodeType {
        self.dom.node_type(node)
    }
    fn local_name(&self, node: Self::Node) -> Option<String> {
        self.dom.local_name(node)
    }
    fn id(&self, node: Self::Node) -> Option<String> {
        self.dom.id(node)
    }
    fn text_len(&self, node: Self::Node) -> usize {
        self.dom.text_len(node)
    }
    fn element_by_id(&self, id: &str) -> Option<Self::Node> {
        self.dom.element_by_id(id)
    }
    fn filter(&self, node: Self::Node) -> Filter {
        if !node.is_element() {
            return Filter::Accept;
        }
        let classes: Vec<&str> = node.attribute("class").unwrap_or("").split_whitespace().collect();
        if self.reject.is_some_and(|reject| classes.contains(&reject)) {
            Filter::Reject
        } else if classes.contains(&self.skip) {
            Filter::Skip
        } else {
            Filter::Accept
        }
    }
}

/// `range.toString()`: the text between two boundaries, in document order.
fn range_text<'a, 'i>(doc: &'a Document<'i>, start: Boundary<Node<'a, 'i>>, end: Boundary<Node<'a, 'i>>) -> String {
    // A boundary as a position in the concatenated text (UTF-16 units).
    let position = |boundary: Boundary<Node<'a, 'i>>| -> usize {
        let mut units = 0;
        let target = if boundary.node.is_text() { None } else { Some(boundary.node.children().nth(boundary.offset)) };
        for node in doc.descendants() {
            match target {
                None if node == boundary.node => return units + boundary.offset,
                Some(Some(child)) if node == child => return units,
                _ => {}
            }
            if node.is_text() {
                units += node.text().unwrap().encode_utf16().count();
            }
        }
        units
    };
    let (from, to) = (position(start), position(end));
    let all: Vec<u16> =
        doc.descendants().filter(|n| n.is_text()).flat_map(|n| n.text().unwrap().encode_utf16().collect::<Vec<_>>()).collect();
    String::from_utf16(&all[from.min(to)..to.max(from)]).unwrap()
}

fn parse_xml(text: &str) -> Document<'_> {
    Document::parse(text).unwrap()
}

const OPF: &str = r#"<?xml version="1.0"?>

<package version="2.0"
         unique-identifier="bookid"
         xmlns="http://www.idpf.org/2007/opf"
         xmlns:dc="http://purl.org/dc/elements/1.1/"
         xmlns:opf="http://www.idpf.org/2007/opf">

    <metadata>
    	<dc:title>…</dc:title>
    	<dc:identifier id="bookid">…</dc:identifier>
    	<dc:creator>…</dc:creator>
        <dc:language>en</dc:language>
    </metadata>

    <manifest>
        <item id="toc"
              properties="nav"
              href="toc.xhtml"
              media-type="application/xhtml+xml"/>
        <item id="titlepage"
              href="titlepage.xhtml"
              media-type="application/xhtml+xml"/>
        <item id="chapter01"
              href="chapter01.xhtml"
              media-type="application/xhtml+xml"/>
        <item id="chapter02"
              href="chapter02.xhtml"
              media-type="application/xhtml+xml"/>
        <item id="chapter03"
              href="chapter03.xhtml"
              media-type="application/xhtml+xml"/>
        <item id="chapter04"
              href="chapter04.xhtml"
              media-type="application/xhtml+xml"/>
    </manifest>

    <spine>
        <itemref id="titleref"  idref="titlepage"/>
        <itemref id="chap01ref" idref="chapter01"/>
        <itemref id="chap02ref" idref="chapter02"/>
        <itemref id="chap03ref" idref="chapter03"/>
        <itemref id="chap04ref" idref="chapter04"/>
    </spine>

</package>"#;

fn first_level(s: &str) -> Cfi {
    match cfi::parse(s) {
        Cfi::Point(path) => Cfi::Point(vec![path[0].clone()]),
        other => other,
    }
}

#[test]
fn spec_package_example_resolves_itemrefs() {
    let doc = parse_xml(OPF);
    let dom = XmlDom(&doc);
    let a = dom.element_by_id("chap01ref").unwrap();
    assert_eq!(cfi::to_element(&dom, &first_level("/6/4[chap01ref]")), Some(a));
    assert_eq!(cfi::to_element(&dom, &first_level("/6/4")), Some(a));
    // fromElements, as the package's section CFIs.
    let itemrefs: Vec<_> = doc.descendants().filter(|n| n.has_tag_name("itemref")).collect();
    assert_eq!(
        cfi::from_elements(&dom, &itemrefs),
        [
            "epubcfi(/6/2[titleref])",
            "epubcfi(/6/4[chap01ref])",
            "epubcfi(/6/6[chap02ref])",
            "epubcfi(/6/8[chap03ref])",
            "epubcfi(/6/10[chap04ref])"
        ]
    );
}

const PAGE: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml">
    <head>
    	<title>…</title>
    </head>

    <body id="body01">
    	<p>…</p>
    	<p>…</p>
    	<p>…</p>
    	<p>…</p>
        <p id="para05">xxx<em>yyy</em>0123456789</p>
    	<p>…</p>
    	<p>…</p>
    	<img id="svgimg" src="foo.svg" alt="…"/>
    	<p>…</p>
    	<p>…</p>
    </body>
</html>"#;

/// The same page with some text nodes removed, CDATA and comments added,
/// and characters changed to entities.
const PAGE2: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml">
    <head>
        <title>…</title>
    </head>
    <body id="body01">
        <p>…</p><p>…</p><p>…</p><p>…</p>
        <p id="para05">xxx<em>yyy</em><![CDATA[]]><!--comment1--><![CDATA[0123]]>4<!--comment2-->5<![CDATA[67]]>&#56;&#57;</p>
        <p>…</p>
        <p>…</p>
        <img id="svgimg" src="foo.svg" alt="…"/>
        <p>…</p>
        <p>…</p>
    </body>
</html>"#;

/// The same page with nodes to be ignored.
const PAGE3: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml">
    <head>
        <title>…</title>
    </head>
    <body id="body01">
        <h1 class="reject">This is ignored!</h1>
        <section class="skip">
            <p class="reject">Also ignored</p>
            <p>…</p><p>…</p><p>…</p><p>…</p>
            <p id="para05">xxx<em>yyy</em><span class="reject">Note: we put ignored text in this span but not the other ones because although the CFI library should ignore them, they won't be ignored by DOM Ranges, which will break the tests.</span><span class="skip">0<span class="skip"><span class="reject"><![CDATA[]]></span>123</span></span>45<span class="reject"><img src="icon.svg"/></span>6789</p>
            <p>…</p>
            <p>…</p>
            <img id="svgimg" src="foo.svg" alt="…"/>
            <p>…</p>
            <p>…</p>
        </section>
    </body>
</html>"#;

fn round_trips<D: Dom>(dom: &D, cfis: &[&str]) {
    for cfi in cfis {
        let (start, end) = cfi::to_range(dom, &cfi::parse(cfi)).unwrap_or_else(|| panic!("no range for {cfi}"));
        assert_eq!(cfi::from_range(dom, start, end), format!("epubcfi({cfi})"));
    }
}

fn check_page(text: &str, filtered: bool) {
    let doc = parse_xml(text);
    let plain = XmlDom(&doc);
    let filter = Filtered { dom: XmlDom(&doc), reject: Some("reject"), skip: "skip" };
    let cfis = [
        "/4[body01]/10[para05]/3:10",
        "/4[body01]/16[svgimg]",
        "/4[body01]/10[para05]/1:0",
        "/4[body01]/10[para05]/2/1:0",
        "/4[body01]/10[para05]/2/1:3",
    ];
    if filtered {
        round_trips(&filter, &cfis)
    } else {
        round_trips(&plain, &cfis)
    }
    for i in 0..10 {
        let cfi = format!("/4/10,/3:{i},/3:{}", i + 1);
        let range = if filtered { cfi::to_range(&filter, &cfi::parse(&cfi)) } else { cfi::to_range(&plain, &cfi::parse(&cfi)) };
        let (start, end) = range.unwrap();
        assert_eq!(range_text(&doc, start, end), i.to_string(), "{cfi}");
    }
}

#[test]
fn spec_page_examples_round_trip() {
    check_page(PAGE, false);
    check_page(PAGE2, false);
    check_page(PAGE, true);
    check_page(PAGE2, true);
    check_page(PAGE3, true);
}

/// Regression: selections inside FILTER_SKIP wrappers keep their offsets
/// (foliate-js issue 100).
#[test]
fn selections_inside_skipped_wrappers_preserve_offsets() {
    let doc = parse_xml(
        r#"<html xmlns="http://www.w3.org/1999/xhtml">
    <head></head>
    <body>
        <p id="test-skip-1">Hello, World</p>
        <p id="test-skip-2"><span class="SKIP">H</span>e<span class="SKIP">ll</span>o, World</p>
    </body>
    </html>"#,
    );
    let dom = Filtered { dom: XmlDom(&doc), reject: None, skip: "SKIP" };
    let para1 = dom.element_by_id("test-skip-1").unwrap();
    let text1 = para1.first_child().unwrap();
    assert_eq!(
        cfi::from_range(&dom, Boundary { node: text1, offset: 3 }, Boundary { node: text1, offset: 8 }),
        "epubcfi(/4/2[test-skip-1],/1:3,/1:8)"
    );
    let para2 = dom.element_by_id("test-skip-2").unwrap();
    let skips: Vec<_> = para2.children().filter(|n| n.attribute("class") == Some("SKIP")).collect();
    let tail2 = para2.last_child().unwrap();
    let expected2 = "epubcfi(/4/4[test-skip-2],/1:3,/1:8)";
    assert_eq!(
        cfi::from_range(&dom, Boundary { node: skips[1].first_child().unwrap(), offset: 1 }, Boundary { node: tail2, offset: 4 }),
        expected2
    );
    let (start, end) = cfi::to_range(&dom, &cfi::parse("/4/4[test-skip-2],/1:3,/1:8")).unwrap();
    assert_eq!(range_text(&doc, start, end), "lo, W");
    assert_eq!(cfi::from_range(&dom, start, end), expected2);
}

#[test]
fn special_characters_in_id_assertions() {
    let opf = parse_xml(
        r#"<?xml version="1.0"?>
<package version="2.0"
         unique-identifier="bookid"
         xmlns="http://www.idpf.org/2007/opf"
         xmlns:dc="http://purl.org/dc/elements/1.1/"
         xmlns:opf="http://www.idpf.org/2007/opf">
    <metadata></metadata>
    <manifest></manifest>
    <spine>
        <itemref id="titleref"  idref="titlepage"/>
        <itemref id="chap0]!/1ref^" idref="chapter01"/>
        <itemref id="chap02ref" idref="chapter02"/>
        <itemref id="chap03ref" idref="chapter03"/>
        <itemref id="chap04ref" idref="chapter04"/>
    </spine>
</package>"#,
    );
    let dom = XmlDom(&opf);
    assert_eq!(cfi::to_element(&dom, &first_level("/6/4[chap0^]!/1ref^^]")), dom.element_by_id("chap0]!/1ref^"));
    assert!(dom.element_by_id("chap0]!/1ref^").is_some());

    let page = parse_xml(
        r#"<html xmlns="http://www.w3.org/1999/xhtml">
    <head>
    	<title>…</title>
    </head>
    <body id="body0]!/1^">
    	<p>…</p>
    	<p>…</p>
    	<p>…</p>
    	<p>…</p>
        <p id="para]/0,/5">xxx<em>yyy</em>0123456789</p>
    	<p>…</p>
    	<p>…</p>
    	<img id="s][vgimg" src="foo.svg" alt="…"/>
    	<p>…</p>
    	<p>…</p>
    </body>
</html>"#,
    );
    let dom = XmlDom(&page);
    round_trips(
        &dom,
        &[
            "/4[body0^]!/1^^]/10[para^]/0^,/5]/3:10",
            "/4[body0^]!/1^^]/16[s^]^[vgimg]",
            "/4[body0^]!/1^^]/10[para^]/0^,/5]/1:0",
            "/4[body0^]!/1^^]/10[para^]/0^,/5]/2/1:0",
            "/4[body0^]!/1^^]/10[para^]/0^,/5]/2/1:3",
        ],
    );
    for i in 0..10 {
        let cfi = format!("/4[body0^]!/1^^]/10[para^]/0^,^/5],/3:{i},/3:{}", i + 1);
        let (start, end) = cfi::to_range(&dom, &cfi::parse(&cfi)).unwrap();
        assert_eq!(range_text(&page, start, end), i.to_string());
    }
}

#[test]
fn compare_orders_cfis() {
    for (a, b, c) in [
        ("/6/4!/10", "/6/4!/10", Ordering::Equal),
        ("/6/4!/2/3:0", "/6/4!/2", Ordering::Greater),
        ("/6/4!/2/4/6/8/10/3:0", "/6/4!/4", Ordering::Less),
        ("/6/4[chap0^]!/1ref^^]!/4[body01^^]/10[para^]^,05^^]", "/6/4!/4/10", Ordering::Equal),
        ("/6/4[chap0^]!/1ref^^]!/4[body01^^],/10[para^]^,05^^],/15:10[foo^]]", "/6/4!/4/12", Ordering::Less),
        ("/6/4", "/6/4!/2", Ordering::Less),
        ("/6/4!/2", "/6/4!/2!/2", Ordering::Less),
    ] {
        assert_eq!(cfi::compare_str(a, b), c, "compare {a} and {b}");
    }
}

// ---------------------------------------------------------------------------
// Injected-tag transparency (vendor/README.md's local change).

const PLAIN: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head/><body><p id="p1">The quick brown fox</p><p>jumps <em>over</em> the dog</p></body></html>"#;
const WRAPPED: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head/><body><p id="p1"><sb-bionic>Th</sb-bionic>e <sb-bionic>qui</sb-bionic>ck <sb-bionic>br</sb-bionic>own <sb-bionic>f</sb-bionic>ox</p><p><sb-bionic>ju</sb-bionic>mps <em><sb-bionic>ov</sb-bionic>er</em> the <sb-bionic>d</sb-bionic>og</p></body></html>"#;

/// The text node and offset holding a text position inside `element`.
fn text_at<'a, 'i>(element: Node<'a, 'i>, mut offset: usize) -> Boundary<Node<'a, 'i>> {
    for node in element.descendants().filter(|n| n.is_text()) {
        let length = node.text().unwrap().encode_utf16().count();
        if offset <= length {
            return Boundary { node, offset };
        }
        offset -= length;
    }
    panic!("offset past the element");
}

#[test]
fn injected_wrappers_leave_cfis_unchanged() {
    let plain = parse_xml(PLAIN);
    let wrapped = parse_xml(WRAPPED);
    let (p, w) = (XmlDom(&plain), XmlDom(&wrapped));
    let pp: Vec<_> = plain.descendants().filter(|n| n.has_tag_name("p")).collect();
    let wp: Vec<_> = wrapped.descendants().filter(|n| n.has_tag_name("p")).collect();
    for (paragraph, start, end) in [(0usize, 0usize, 19usize), (0, 2, 7), (0, 1, 3), (1, 0, 4), (1, 0, 2)] {
        let expected = cfi::from_range(&p, text_at(pp[paragraph], start), text_at(pp[paragraph], end));
        let actual = cfi::from_range(&w, text_at(wp[paragraph], start), text_at(wp[paragraph], end));
        assert_eq!(actual, expected, "paragraph {paragraph} {start}..{end}");
        // And back: the CFI names the same text in both documents.
        let (s, e) = cfi::to_range(&w, &cfi::parse(&expected)).unwrap();
        let (ps, pe) = cfi::to_range(&p, &cfi::parse(&expected)).unwrap();
        assert_eq!(range_text(&wrapped, s, e), range_text(&plain, ps, pe));
    }
    // A boundary on a wrapper element maps into its text.
    let wrapper = wp[0].descendants().find(|n| n.has_tag_name("sb-bionic")).unwrap();
    assert_eq!(cfi::from_range(&w, Boundary { node: wrapper, offset: 0 }, Boundary { node: wrapper, offset: 0 }), "epubcfi(/4/2[p1]/1:0)");
    assert_eq!(
        cfi::from_range(&w, Boundary { node: wrapper, offset: 0 }, Boundary { node: wrapper, offset: 1 }),
        "epubcfi(/4/2[p1],/1:0,/1:2)"
    );
    // The emphasised element's own index is unchanged.
    assert_eq!(cfi::from_range(&w, text_at(wp[1], 6), text_at(wp[1], 6)), cfi::from_range(&p, text_at(pp[1], 6), text_at(pp[1], 6)));
    let em = wp[1].children().find(|n| n.has_tag_name("em")).unwrap();
    assert_eq!(cfi::from_elements(&w, &[em]), ["epubcfi(/4/4/2)"]);
}

#[test]
fn parse_and_print_round_trip() {
    for s in [
        "epubcfi(/6/4[chap01ref]!/4[body01]/10[para05]/3:10)",
        "epubcfi(/6/4[chap01ref]!/4[body01]/10[para05],/2/1:1,/3:4)",
        "epubcfi(/4[body0^]!/1^^]/16[s^]^[vgimg])",
        "epubcfi(/6/2~1.5@20:30.5)",
        "epubcfi(/6/2[id;s=b])",
        "epubcfi(/6/3:4[yyy,zzz;s=a])",
        "epubcfi(/6/3:4[;s=a])",
    ] {
        assert_eq!(cfi::parse(s).to_string(), s);
    }
    // Offsets print only on odd (character data) steps.
    assert_eq!(cfi::parse("/6/4:3").to_string(), "epubcfi(/6/4)");
    assert_eq!(cfi::collapse_str("epubcfi(/6/4!/4/10,/3:1,/3:5)", true), "epubcfi(/6/4!/4/10/3:5)");
    assert_eq!(cfi::join_indir(&["epubcfi(/6/4)", "epubcfi(/4/2/1:0)"]), "epubcfi(/6/4!/4/2/1:0)");
    assert_eq!(
        cfi::build_range(&cfi::parse("/6/4!/4/10/3:1"), &cfi::parse("/6/4!/4/12/1:2")).to_string(),
        "epubcfi(/6/4!/4,/10/3:1,/12/1:2)"
    );
    assert_eq!(cfi::fake::from_index(3), "epubcfi(/6/8)");
    assert!(cfi::is_cfi("epubcfi(/6/2)") && !cfi::is_cfi("epubcfi(/6/2\n)") && !cfi::is_cfi("/6/2"));
}
