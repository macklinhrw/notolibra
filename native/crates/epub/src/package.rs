//! The package document: the parts of `src/epub/vendor/epub.js` the reader
//! uses (`EPUB.init`, `Resources`, `getMetadata`, `parseNav`, `parseNCX`,
//! `resolveHref`, `resolveCFI`, `splitTOCHref`), plus `archive.ts`'s
//! "no readable chapters" check.
//!
//! Ported from foliate-js, revision 78914aef4466eb960965702401634c2cb348e9b1
//! (MIT, Copyright (c) 2022 John Factotum; src/epub/vendor/LICENSE).
//!
//! Errors carry the JavaScript's messages, including V8's for the
//! `TypeError`s malformed packages raise (a missing `<metadata>`, an empty
//! spine). XML parse errors read `XML parsing error: <path>` followed by
//! roxmltree's description rather than Chromium's. Element lookups without
//! the namespace in use (`getElementsByTagName`) match local names.
//!
//! Spine indices ([`Package::resolve_href`], [`Package::resolve_cfi`]) are
//! positions in [`Package::spine`], as in foliate-js; they equal section
//! indices unless an `<itemref>` names no manifest item.

use crate::cfi::{self, Cfi, OwnedDom, XmlDom};
use crate::js;
use crate::names::Localized;
use crate::url::resolve_url;
use roxmltree::{Document, Node};
use std::collections::HashMap;

pub(crate) const NS_CONTAINER: &str = "urn:oasis:names:tc:opendocument:xmlns:container";
pub(crate) const NS_XHTML: &str = "http://www.w3.org/1999/xhtml";
pub(crate) const NS_OPF: &str = "http://www.idpf.org/2007/opf";
pub(crate) const NS_EPUB: &str = "http://www.idpf.org/2007/ops";
pub(crate) const NS_DC: &str = "http://purl.org/dc/elements/1.1/";
pub(crate) const NS_ENC: &str = "http://www.w3.org/2001/04/xmlenc#";
pub(crate) const NS_NCX: &str = "http://www.daisy.org/z3986/2005/ncx/";
const NS_XML: &str = "http://www.w3.org/XML/1998/namespace";
const MIME_NCX: &str = "application/x-dtbncx+xml";

/// `PREFIX`: the reserved prefixes.
const PREFIXES: &[(&str, &str)] = &[
    ("a11y", "http://www.idpf.org/epub/vocab/package/a11y/#"),
    ("dcterms", "http://purl.org/dc/terms/"),
    ("marc", "http://id.loc.gov/vocabulary/"),
    ("media", "http://www.idpf.org/epub/vocab/overlays/#"),
    ("onix", "http://www.editeur.org/ONIX/book/codelists/current.html#"),
    ("rendition", "http://www.idpf.org/vocab/rendition/#"),
    ("schema", "http://schema.org/"),
    ("xsd", "http://www.w3.org/2001/XMLSchema#"),
    ("msv", "http://www.idpf.org/epub/vocab/structure/magazine/#"),
    ("prism", "http://www.prismstandard.org/specifications/3.0/PRISM_CV_Spec_3.0.htm#"),
];
const RENDITION: &str = "http://www.idpf.org/vocab/rendition/#";
const MARC_RELATORS: &str = "http://id.loc.gov/vocabulary/relators";

/// `RELATORS`.
const RELATORS: &[(&str, &str)] = &[
    ("art", "artist"),
    ("aut", "author"),
    ("clr", "colorist"),
    ("edt", "editor"),
    ("ill", "illustrator"),
    ("nrt", "narrator"),
    ("trl", "translator"),
    ("pbl", "publisher"),
];

/// A contents, page-list or landmarks entry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TocItem {
    pub label: String,
    pub href: Option<String>,
    pub subitems: Vec<TocItem>,
    /// Landmarks' and guide references' `epub:type` / `type` values.
    pub types: Vec<String>,
}

/// A manifest `<item>`, its href resolved against the package document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ManifestItem {
    pub href: String,
    pub id: Option<String>,
    pub media_type: Option<String>,
    pub properties: Vec<String>,
    pub media_overlay: Option<String>,
}

/// A spine `<itemref>`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpineItem {
    pub idref: Option<String>,
    pub id: Option<String>,
    pub linear: Option<String>,
    pub properties: Vec<String>,
}

/// A readable section: a spine item whose manifest item exists.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    /// The manifest item's href (foliate-js's section `id`).
    pub href: String,
    pub media_type: String,
    pub linear: Option<String>,
    /// The `<itemref>`'s CFI in the package document, e.g. `epubcfi(/6/4[ch1])`.
    pub cfi: String,
    pub page_spread: Option<String>,
    /// The section's position in [`Package::spine`].
    pub spine_index: usize,
}

/// A `dc:creator` or `dc:contributor`, with the webpub keys its roles map
/// to (`author`, `translator`, …; `contributor` for an unknown role).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contributor {
    pub name: String,
    pub sort_as: Option<String>,
    pub keys: Vec<String>,
}

/// A parsed EPUB package.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Package {
    pub opf_path: String,
    /// `localized(metadata.title).trim()`, as the library shows it.
    pub title: String,
    /// `contributors(metadata.author ?? metadata.creator)`.
    pub author: String,
    /// The first `dc:language`.
    pub language: Option<String>,
    pub identifier: String,
    /// `contributors(metadata.publisher)`.
    pub publisher: String,
    pub contributors: Vec<Contributor>,
    pub sections: Vec<Section>,
    pub spine: Vec<SpineItem>,
    pub manifest: Vec<ManifestItem>,
    pub toc: Vec<TocItem>,
    pub page_list: Vec<TocItem>,
    pub landmarks: Vec<TocItem>,
    pub guide: Vec<TocItem>,
    /// `rendition:layout`, or `pre-paginated` from the iBooks/Kobo options.
    pub layout: Option<String>,
    /// `rendition:spread` (fixed-layout.js: `none` shows one page at a time).
    pub spread: Option<String>,
    pub fixed_layout: bool,
    /// The spine's `page-progression-direction`.
    pub dir: Option<String>,
    /// The cover image's href and media type.
    pub cover: Option<(String, String)>,
    opf: OwnedDom,
    /// `ncxPath`.
    ncx_path: Option<String>,
}

/// Loads an archive entry by name: `Ok(None)` when missing.
pub type Loader<'a> = dyn FnMut(&str) -> Result<Option<Vec<u8>>, String> + 'a;

/// `loadText`: the entry as text (`Blob.text()`: UTF-8, BOM dropped);
/// `None` when missing or empty (`#loadXML`'s `if (!str) return null`).
fn load_text(load: &mut Loader, uri: &str) -> Result<Option<String>, String> {
    let Some(bytes) = load(uri)? else { return Ok(None) };
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let text = String::from_utf8_lossy(bytes).into_owned();
    Ok((!text.is_empty()).then_some(text))
}

/// Parses XML as `DOMParser` would for `application/xml`.
pub(crate) fn parse_xml<'a>(text: &'a str, uri: &str) -> Result<Document<'a>, String> {
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..roxmltree::ParsingOptions::default() };
    Document::parse_with_options(text, options).map_err(|error| format!("XML parsing error: {uri}\n{error}"))
}

/// `normalizeWhitespace`: ASCII whitespace collapsed and trimmed.
pub(crate) fn normalize_whitespace(s: &str) -> String {
    s.split(['\t', '\n', '\u{0C}', '\r', ' ']).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

/// `textContent`.
pub(crate) fn text_content(node: Node) -> String {
    node.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect()
}

/// `getElementText`.
pub(crate) fn element_text(node: Option<Node>) -> String {
    node.map(|node| normalize_whitespace(&text_content(node))).unwrap_or_default()
}

/// `.split(/\s/)`.
fn split_space(s: &str) -> Vec<String> {
    s.split(js::is_space).map(str::to_owned).collect()
}

/// `getAttribute('xml:lang')`.
fn xml_lang<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    node.attribute((NS_XML, "lang"))
}

/// `childGetter(doc, ns)`: elements matched by namespace and local name, or
/// by local name alone when the namespace doesn't appear on the document
/// element.
#[derive(Clone, Copy)]
pub(crate) struct Getter<'n> {
    ns: &'n str,
    use_ns: bool,
}

impl<'n> Getter<'n> {
    pub(crate) fn new(doc: &Document, ns: &'n str) -> Getter<'n> {
        let root = doc.root_element();
        let use_ns = root.lookup_namespace_uri(None) == Some(ns) || root.namespaces().any(|n| n.name().is_some() && n.uri() == ns);
        Getter { ns, use_ns }
    }

    fn matches(&self, node: Node, name: &str) -> bool {
        node.is_element() && node.tag_name().name() == name && (!self.use_ns || node.tag_name().namespace() == Some(self.ns))
    }

    /// `$`: the first matching child.
    pub(crate) fn child<'a, 'i>(&self, node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
        node.children().find(|child| self.matches(*child, name))
    }

    /// `$$`: every matching child.
    pub(crate) fn children<'a, 'i>(&self, node: Node<'a, 'i>, name: &str) -> Vec<Node<'a, 'i>> {
        node.children().filter(|child| self.matches(*child, name)).collect()
    }

    /// `$$$`: every matching descendant.
    pub(crate) fn descendants<'a, 'i>(&self, doc: &'a Document<'i>, name: &str) -> Vec<Node<'a, 'i>> {
        doc.descendants().filter(|node| self.matches(*node, name)).collect()
    }
}

const NO_CHILDREN: &str = "Cannot read properties of undefined (reading 'children')";

/// `getIdentifier(opf)`: the `unique-identifier` element's text (looked up
/// by id, `"null"` when the attribute is missing), else the first
/// `dc:identifier`'s.
pub(crate) fn identifier(opf: &Document) -> String {
    let id = opf.root_element().attribute("unique-identifier").unwrap_or("null");
    let by_id = opf.descendants().find(|node| node.is_element() && node.attribute("id") == Some(id));
    element_text(by_id.or_else(|| {
        opf.descendants()
            .find(|node| node.is_element() && node.tag_name().namespace() == Some(NS_DC) && node.tag_name().name() == "identifier")
    }))
}

/// `getUUID(opf)`: the last `:`-separated segment of the first
/// `dc:identifier` that contains a lowercase UUID; empty without one.
pub(crate) fn uuid(opf: &Document) -> String {
    for node in opf
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().namespace() == Some(NS_DC) && node.tag_name().name() == "identifier")
    {
        let text = element_text(Some(node));
        let id = text.rsplit(':').next().unwrap_or("").to_owned();
        if contains_uuid(&id) {
            return id;
        }
    }
    String::new()
}

/// `/([0-9a-f]{8})-([0-9a-f]{4})-([0-9a-f]{4})-([0-9a-f]{4})-([0-9a-f]{12})/`
fn contains_uuid(s: &str) -> bool {
    let bytes = s.as_bytes();
    let groups = [8, 4, 4, 4, 12];
    (0..bytes.len()).any(|start| {
        let mut at = start;
        for (index, &length) in groups.iter().enumerate() {
            if index > 0 {
                if bytes.get(at) != Some(&b'-') {
                    return false;
                }
                at += 1;
            }
            for _ in 0..length {
                if !bytes.get(at).is_some_and(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b)) {
                    return false;
                }
                at += 1;
            }
        }
        true
    })
}

/// The package path `container.xml` names: the first `rootfile` with media
/// type `application/oebps-package+xml`; `Ok(None)` when it has no
/// `full-path`.
pub(crate) fn opf_path(container: &Document) -> Result<Option<String>, String> {
    let rootfiles: Vec<Node> = container
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().namespace() == Some(NS_CONTAINER) && node.tag_name().name() == "rootfile")
        .filter(|node| node.attribute("media-type") == Some("application/oebps-package+xml"))
        .collect();
    let Some(first) = rootfiles.first() else { return Err("No package document defined in container".into()) };
    Ok(first.attribute("full-path").map(str::to_owned))
}

/// `getPageSpread(properties)`.
fn page_spread(properties: &[String]) -> Option<String> {
    for p in properties {
        match p.as_str() {
            "page-spread-left" | "rendition:page-spread-left" => return Some("left".into()),
            "page-spread-right" | "rendition:page-spread-right" => return Some("right".into()),
            "rendition:page-spread-center" => return Some("center".into()),
            _ => {}
        }
    }
    None
}

impl Package {
    /// `EPUB.init()` over `load`, then `archive.ts`'s check that the book
    /// has sections.
    pub fn parse(load: &mut Loader) -> Result<Package, String> {
        let container_text = load_text(load, "META-INF/container.xml")?.ok_or("Failed to load container file")?;
        let container = parse_xml(&container_text, "META-INF/container.xml")?;
        let opf_path = opf_path(&container)?;
        let opf_text = match &opf_path {
            Some(path) => load_text(load, path)?,
            None => None,
        };
        let (Some(opf_path), Some(opf_text)) = (opf_path, opf_text) else { return Err("Failed to load package document".into()) };
        let opf = parse_xml(&opf_text, &opf_path)?;
        // Encryption is applied by the archive; a malformed encryption.xml
        // still fails here, as `#loadXML` throws.
        if let Some(text) = load_text(load, "META-INF/encryption.xml")? {
            parse_xml(&text, "META-INF/encryption.xml")?;
        }
        let mut package = Package { opf_path: opf_path.clone(), ..Package::default() };
        let cfis = package.read_resources(&opf, &opf_path)?;
        for (index, item) in package.spine.iter().enumerate() {
            let Some(manifest) = package.item_by_id(item.idref.as_deref()) else { continue };
            package.sections.push(Section {
                href: manifest.href.clone(),
                media_type: manifest.media_type.clone().unwrap_or_default(),
                linear: item.linear.clone(),
                cfi: cfis.get(index).cloned().unwrap_or_default(),
                page_spread: page_spread(&item.properties),
                spine_index: index,
            });
        }
        package.read_navigation(load);
        package.read_metadata(&opf)?;
        package.read_display_options(load)?;
        package.fixed_layout = package.layout.as_deref() == Some("pre-paginated");
        package.opf = OwnedDom::new(&opf);
        if package.sections.is_empty() {
            return Err("This EPUB has no readable chapters.".into());
        }
        Ok(package)
    }

    /// `new Resources({ opf, resolveHref })`; returns the itemrefs' CFIs.
    fn read_resources(&mut self, opf: &Document, opf_path: &str) -> Result<Vec<String>, String> {
        let get = Getter::new(opf, NS_OPF);
        let root = opf.root_element();
        let manifest = get.child(root, "manifest");
        let spine = get.child(root, "spine").ok_or(NO_CHILDREN)?;
        let itemrefs = get.children(spine, "itemref");
        let manifest = manifest.ok_or(NO_CHILDREN)?;
        let resolve = |href: Option<&str>| resolve_url(href.unwrap_or("null"), opf_path);
        let attr = |node: Node, name: &str| node.attribute(name).map(str::to_owned);
        self.manifest = get
            .children(manifest, "item")
            .into_iter()
            .map(|item| ManifestItem {
                href: resolve(item.attribute("href")),
                id: attr(item, "id"),
                media_type: attr(item, "media-type"),
                properties: item.attribute("properties").map(split_space).unwrap_or_default(),
                media_overlay: attr(item, "media-overlay"),
            })
            .collect();
        self.spine = itemrefs
            .iter()
            .map(|item| SpineItem {
                idref: attr(*item, "idref"),
                id: attr(*item, "id"),
                linear: attr(*item, "linear"),
                properties: item.attribute("properties").map(split_space).unwrap_or_default(),
            })
            .collect();
        self.dir = attr(spine, "page-progression-direction");
        self.ncx_path = self
            .item_by_id(spine.attribute("toc"))
            .or_else(|| self.manifest.iter().find(|item| item.media_type.as_deref() == Some(MIME_NCX)))
            .map(|item| item.href.clone());
        if let Some(guide) = get.child(root, "guide") {
            for reference in get.children(guide, "reference") {
                let types = reference.attribute("type").ok_or("Cannot read properties of null (reading 'split')")?;
                self.guide.push(TocItem {
                    label: attr(reference, "title").unwrap_or_default(),
                    href: Some(resolve(reference.attribute("href"))),
                    subitems: Vec::new(),
                    types: split_space(types),
                });
            }
        }
        let cover = self
            .item_by_property("cover-image")
            .or_else(|| {
                // EPUB 2 compatibility.
                let meta = get.descendants(opf, "meta").into_iter().find(|meta| meta.attribute("name") == Some("cover"))?;
                self.item_by_id(meta.attribute("content"))
            })
            .or_else(|| {
                let href = self.guide.iter().find(|reference| reference.types.iter().any(|t| t == "cover"))?.href.clone()?;
                self.manifest_item(&href)
            });
        self.cover = cover.map(|item| (item.href.clone(), item.media_type.clone().unwrap_or_default()));
        if itemrefs.is_empty() {
            return Err("Cannot destructure property 'parentNode' of 'elements[0]' as it is undefined.".into());
        }
        Ok(cfi::from_elements(&XmlDom(opf), &itemrefs))
    }

    /// The navigation document, else the NCX; the guide for landmarks.
    /// Their errors are only logged in foliate-js (`console.warn`).
    fn read_navigation(&mut self, load: &mut Loader) {
        let nav_path = self.item_by_property("nav").map(|item| item.href.clone());
        let (mut toc, mut page_list, mut landmarks) = (None, None, None);
        if let Some(path) = nav_path {
            let text = load_text(load, &path).ok().flatten();
            if let Some(nav) = text.as_deref().and_then(|text| parse_xml(text, &path).ok()).and_then(|doc| parse_nav(&doc, &path)) {
                (toc, page_list, landmarks) = nav;
            }
        }
        if toc.is_none()
            && let Some(path) = self.ncx_path.clone()
        {
            let text = load_text(load, &path).ok().flatten();
            if let Some(ncx) = text.as_deref().and_then(|text| parse_xml(text, &path).ok()).and_then(|doc| parse_ncx(&doc, &path)) {
                (toc, page_list) = ncx;
            }
        }
        self.toc = toc.unwrap_or_default();
        self.page_list = page_list.unwrap_or_default();
        self.landmarks = landmarks.unwrap_or_else(|| self.guide.clone());
    }

    /// `getMetadata(opf)`: the title, contributors, language, publisher and
    /// rendition layout.
    fn read_metadata(&mut self, opf: &Document) -> Result<(), String> {
        let get = Getter::new(opf, NS_OPF);
        let root = opf.root_element();
        let metadata = get.child(root, "metadata").ok_or(NO_CHILDREN)?;
        let children: Vec<Node> = metadata.children().filter(|node| node.is_element()).collect();
        let dc: Vec<Node> = children.iter().copied().filter(|node| node.tag_name().namespace() == Some(NS_DC)).collect();
        let metas: Vec<Node> = children
            .iter()
            .copied()
            .filter(|node| {
                node.tag_name().namespace() == Some(NS_OPF) && node.tag_name().name() == "meta" && node.attribute("name").is_none()
            })
            .collect();
        if dc.is_empty() {
            return Err("Object.groupBy called on null or undefined".into());
        }
        let mut refines: HashMap<Option<String>, Vec<Node>> = HashMap::new();
        for meta in &metas {
            refines.entry(meta.attribute("refines").map(str::to_owned)).or_default().push(*meta);
        }
        let context = MetaContext {
            refines,
            prefixes: prefixes(opf),
            base_lang: xml_lang(metadata).or_else(|| xml_lang(root)).unwrap_or("und").to_owned(),
        };
        let mut groups: Vec<(String, Vec<Meta>)> = Vec::new();
        for node in &dc {
            let meta = context.parse(*node, 0)?;
            let name = node.tag_name().name();
            match groups.iter_mut().find(|(key, _)| key == name) {
                Some((_, list)) => list.push(meta),
                None => groups.push((name.to_owned(), vec![meta])),
            }
        }
        let group = |name: &str| groups.iter().find(|(key, _)| key == name).map(|(_, list)| list.as_slice()).unwrap_or(&[]);
        let properties = context.properties(None, 0)?.unwrap_or_default();

        let titles = group("title");
        let main = titles.iter().find(|x| x.prop_value("title-type") == Some("main")).or(titles.first());
        self.title = js::trim(&context.language_map(main).unwrap_or_default()).to_owned();
        self.language = group("language").iter().map(|x| x.value.clone()).find(|value| !value.is_empty());
        self.identifier = identifier(opf);

        let mut publishers: Vec<String> = group("publisher").iter().map(|x| context.language_map(Some(x)).unwrap_or_default()).collect();
        for (list, default) in [(group("creator"), "author"), (group("contributor"), "contributor")] {
            for x in list {
                let contributor = context.contributor(x, default);
                if contributor.keys.iter().any(|key| key == "publisher") {
                    publishers.push(contributor.name.clone());
                }
                self.contributors.push(contributor);
            }
        }
        let names = |list: &mut dyn Iterator<Item = &String>| {
            list.map(|name| js::trim(name).to_owned()).filter(|name| !name.is_empty()).collect::<Vec<_>>().join(", ")
        };
        self.author = names(&mut self.contributors.iter().filter(|c| c.keys.iter().any(|key| key == "author")).map(|c| &c.name));
        self.publisher = names(&mut publishers.iter());

        for (key, list) in &properties {
            if let Some(rest) = key.strip_prefix(RENDITION) {
                match camel(rest).as_str() {
                    "layout" => self.layout = list.first().map(|x| x.value.clone()),
                    "spread" => self.spread = list.first().map(|x| x.value.clone()),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// `getDisplayOptions` of the iBooks or Kobo display options file.
    fn read_display_options(&mut self, load: &mut Loader) -> Result<(), String> {
        const IBOOKS: &str = "META-INF/com.apple.ibooks.display-options.xml";
        const KOBO: &str = "META-INF/com.kobobooks.display-options.xml";
        let (text, uri) = match load_text(load, IBOOKS)? {
            Some(text) => (Some(text), IBOOKS),
            None => (load_text(load, KOBO)?, KOBO),
        };
        let Some(text) = text else { return Ok(()) };
        let doc = parse_xml(&text, uri)?;
        let option = |name: &str| {
            element_text(
                doc.descendants()
                    .find(|node| node.is_element() && node.tag_name().name() == "option" && node.attribute("name") == Some(name)),
            )
        };
        if option("fixed-layout") == "true" && self.layout.is_none() {
            self.layout = Some("pre-paginated".into());
        }
        if option("open-to-spread") == "false" {
            let right_to_left = self.dir.as_deref() == Some("rtl");
            let section = self
                .sections
                .iter_mut()
                .find(|section| section.linear.as_deref() != Some("no"))
                .ok_or("Cannot read properties of undefined (reading 'pageSpread')")?;
            if section.page_spread.is_none() {
                section.page_spread = Some(if right_to_left { "left" } else { "right" }.into());
            }
        }
        Ok(())
    }

    /// `getItemByID(id)` (the last item with that id, as a `Map` keeps).
    pub fn item_by_id(&self, id: Option<&str>) -> Option<&ManifestItem> {
        self.manifest.iter().rev().find(|item| item.id.as_deref() == id)
    }

    /// `getItemByProperty(property)`.
    pub fn item_by_property(&self, property: &str) -> Option<&ManifestItem> {
        self.manifest.iter().find(|item| item.properties.iter().any(|p| p == property))
    }

    /// `getItemByHref(href)`: the manifest item at a resolved archive path.
    pub fn manifest_item(&self, href: &str) -> Option<&ManifestItem> {
        self.manifest.iter().find(|item| item.href == href)
    }

    /// `resolveHref(href)`: the spine index of `path#fragment`'s item and
    /// the fragment. `None` where foliate-js returns null, finds no spine
    /// entry (-1) or throws (a malformed escape).
    pub fn resolve_href(&self, href: &str) -> Option<(usize, Option<String>)> {
        let mut pieces = href.split('#');
        let path = js::decode_uri(pieces.next().unwrap_or(""))?;
        let hash = pieces.next().filter(|hash| !hash.is_empty()).map(str::to_owned);
        let item = self.manifest_item(&path)?;
        let index = self.spine.iter().position(|spine| spine.idref == item.id)?;
        Some((index, hash))
    }

    /// `resolveCFI(cfi)`: the spine index the first step names in the
    /// package document, and the rest of the CFI (local to that section).
    /// As in foliate-js, an `<itemref>` found at all is looked up again
    /// without the last step's id assertion (its `nodeName !== 'idref'`
    /// test always holds).
    pub fn resolve_cfi(&self, cfi: &str) -> Option<(usize, Cfi)> {
        let (mut top, rest) = match cfi::parse(cfi) {
            Cfi::Point(mut path) if !path.is_empty() => {
                let top = path.remove(0);
                (top, Cfi::Point(path))
            }
            Cfi::Range { mut parent, start, end } if !parent.is_empty() => {
                let top = parent.remove(0);
                (top, Cfi::Range { parent, start, end })
            }
            _ => return None,
        };
        let mut itemref = cfi::to_element_parts(&self.opf, &top);
        if itemref.is_some() {
            if let Some(last) = top.last_mut() {
                last.id = None;
            }
            itemref = cfi::to_element_parts(&self.opf, &top);
        }
        let node = itemref?;
        if cfi::Dom::node_type(&self.opf, node) != cfi::NodeType::Element {
            return None;
        }
        let idref = self.opf.attribute(node, "idref");
        let index = self.spine.iter().position(|item| item.idref.as_deref() == idref)?;
        Some((index, rest))
    }

    /// `splitTOCHref(href)`: the path and the fragment.
    pub fn split_toc_href(href: Option<&str>) -> (Option<String>, Option<String>) {
        let Some(href) = href else { return (None, None) };
        let mut pieces = href.split('#');
        (pieces.next().map(str::to_owned), pieces.next().map(str::to_owned))
    }
}

/// `camel`: lowercase, with `-x`/`:x` as `X`.
fn camel(s: &str) -> String {
    let lower = s.to_lowercase();
    let mut out = String::new();
    let mut chars = lower.chars().peekable();
    while let Some(c) = chars.next() {
        if matches!(c, '-' | ':')
            && let Some(next) = chars.next()
        {
            out.extend(next.to_uppercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// `getPrefixes(doc)`: the reserved prefixes and the `prefix` attribute's,
/// read with `/(.+): +(.+)[ \t\r\n]*/g` exactly (greedy, so a line declaring
/// two prefixes yields one odd pair, as in foliate-js).
fn prefixes(doc: &Document) -> Vec<(String, String)> {
    let mut map: Vec<(String, String)> = PREFIXES.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
    let root = doc.root_element();
    let value = root.attribute((NS_EPUB, "prefix")).filter(|v| !v.is_empty()).or_else(|| root.attribute("prefix"));
    let Some(value) = value else { return map };
    for (prefix, url) in prefix_pairs(value) {
        match map.iter_mut().find(|(key, _)| *key == prefix) {
            Some(entry) => entry.1 = url,
            None => map.push((prefix, url)),
        }
    }
    map
}

/// The matches of `/(.+): +(.+)[ \t\r\n]*/g` (`.` stops at line terminators).
fn prefix_pairs(value: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = value.chars().collect();
    let mut pairs = Vec::new();
    let mut pos = 0;
    while pos < chars.len() {
        let end = chars[pos..].iter().position(|c| js::is_line_terminator(*c)).map_or(chars.len(), |i| pos + i);
        // The greedy prefix ends at the last ": " that leaves a character.
        let colon = (pos + 1..end).rev().find(|&i| chars[i] == ':' && i + 2 < end && chars[i + 1] == ' ');
        let Some(colon) = colon else {
            pos = end + 1;
            continue;
        };
        let mut start = colon + 1;
        while start < end && chars[start] == ' ' {
            start += 1;
        }
        start = start.min(end - 1);
        pairs.push((chars[pos..colon].iter().collect(), chars[start..end].iter().collect()));
        let mut next = end;
        while next < chars.len() && matches!(chars[next], ' ' | '\t' | '\r' | '\n') {
            next += 1;
        }
        pos = next;
    }
    pairs
}

/// One parsed metadata element (`parse` in `getMetadata`).
#[derive(Clone, Debug, Default)]
struct Meta {
    lang: Option<String>,
    value: String,
    scheme: Option<String>,
    /// Refining metas by property, in first-seen order.
    props: Vec<(String, Vec<Meta>)>,
    /// `opf:` attributes.
    attrs: Vec<(String, String)>,
}

impl Meta {
    fn prop(&self, name: &str) -> &[Meta] {
        self.props.iter().find(|(key, _)| key == name).map(|(_, list)| list.as_slice()).unwrap_or(&[])
    }

    /// `prop(x, p)`: the first refining value.
    fn prop_value(&self, name: &str) -> Option<&str> {
        self.prop(name).first().map(|x| x.value.as_str())
    }

    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }
}

struct MetaContext<'a, 'i> {
    refines: HashMap<Option<String>, Vec<Node<'a, 'i>>>,
    prefixes: Vec<(String, String)>,
    base_lang: String,
}

impl MetaContext<'_, '_> {
    /// `getPropertyURL(value, prefixes)`.
    fn property_url(&self, value: Option<&str>) -> Option<String> {
        let value = value.filter(|value| !value.is_empty())?;
        let mut pieces = value.split(':');
        let a = pieces.next().unwrap_or("");
        let b = pieces.next().filter(|b| !b.is_empty());
        let (prefix, reference) = match b {
            Some(b) => (a, b),
            None => return None,
        };
        let base = self.prefixes.iter().find(|(key, _)| key == prefix)?;
        Some(format!("{}{reference}", base.1))
    }

    fn parse(&self, node: Node, depth: usize) -> Result<Meta, String> {
        let scheme = node.attribute("scheme");
        Ok(Meta {
            lang: xml_lang(node).map(str::to_owned),
            value: element_text(Some(node)),
            scheme: self.property_url(scheme).or_else(|| scheme.map(str::to_owned)),
            props: self.properties(Some(node), depth + 1)?.unwrap_or_default(),
            attrs: node
                .attributes()
                .filter(|a| a.namespace() == Some(NS_OPF))
                .map(|a| (a.name().to_owned(), a.value().to_owned()))
                .collect(),
        })
    }

    /// The group key of a meta: its property URL, or the raw property
    /// (`"null"` without one, as `Object.groupBy` stringifies it).
    fn property_key(&self, node: Node) -> String {
        let property = node.attribute("property");
        self.property_url(property).or_else(|| property.map(str::to_owned)).unwrap_or_else(|| "null".into())
    }

    /// `getProperties(el)`: the metas refining `el` (`#id`, `#null` without
    /// an id) or, for `None`, the unrefining ones, grouped by property.
    fn properties(&self, node: Option<Node>, depth: usize) -> Result<Option<Vec<(String, Vec<Meta>)>>, String> {
        if depth > 256 {
            return Err("Maximum call stack size exceeded".into());
        }
        let key = node.map(|node| format!("#{}", node.attribute("id").unwrap_or("null")));
        let Some(metas) = self.refines.get(&key) else { return Ok(None) };
        let mut groups: Vec<(String, Vec<Meta>)> = Vec::new();
        for meta in metas {
            let parsed = self.parse(*meta, depth)?;
            let key = self.property_key(*meta);
            match groups.iter_mut().find(|(k, _)| *k == key) {
                Some((_, list)) => list.push(parsed),
                None => groups.push((key, vec![parsed])),
            }
        }
        Ok(Some(groups))
    }

    /// `localized(makeLanguageMap(x))`: the value itself, or the first value
    /// of the language map JavaScript would build.
    fn language_map(&self, x: Option<&Meta>) -> Option<String> {
        let x = x?;
        let alts = x.prop("alternate-script");
        let alt_rep = x.attr("alt-rep").filter(|v| !v.is_empty());
        let plain_lang = x.lang.as_deref().is_none_or(|lang| lang.is_empty() || lang == self.base_lang);
        if alts.is_empty() && plain_lang && alt_rep.is_none() {
            return Some(x.value.clone());
        }
        let mut map = Localized::default();
        map.set(x.lang.as_deref().unwrap_or(&self.base_lang), &x.value);
        if let Some(alt_rep) = alt_rep {
            map.set(x.attr("alt-rep-lang").unwrap_or("undefined"), alt_rep);
        }
        for y in alts {
            let key = y.lang.as_deref().unwrap_or("null");
            if !map.has(key) {
                map.set(key, &y.value);
            }
        }
        Some(map.first().to_owned())
    }

    /// `makeContributor` and `remapContributor(defaultKey)`.
    fn contributor(&self, x: &Meta, default: &str) -> Contributor {
        let roles: Vec<Option<String>> = if x.props.iter().any(|(key, _)| key == "role") {
            x.prop("role")
                .iter()
                .filter(|role| role.scheme.as_deref() == Some(MARC_RELATORS))
                .map(|role| Some(role.value.clone()))
                .collect()
        } else {
            vec![x.attr("role").map(str::to_owned)]
        };
        let mut keys: Vec<String> = Vec::new();
        for role in roles {
            let key = role
                .and_then(|role| RELATORS.iter().find(|(code, _)| *code == role).map(|(_, key)| (*key).to_owned()))
                .unwrap_or_else(|| default.to_owned());
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        if keys.is_empty() {
            keys.push(default.to_owned());
        }
        let sort_as = self.language_map(x.prop("file-as").first()).or_else(|| x.attr("file-as").map(str::to_owned));
        Contributor { name: self.language_map(Some(x)).unwrap_or_default(), sort_as, keys }
    }
}

type NavLists = (Option<Vec<TocItem>>, Option<Vec<TocItem>>, Option<Vec<TocItem>>);

/// `resolveHref` in `parseNav`/`parseNCX`: `decodeURI(resolveURL(href, base))`
/// for a nonempty href; `Err` where `decodeURI` throws.
fn nav_href(href: Option<&str>, base: &str) -> Result<Option<String>, ()> {
    match href.filter(|href| !href.is_empty()) {
        Some(href) => js::decode_uri(&resolve_url(href, base)).map(Some).ok_or(()),
        None => Ok(None),
    }
}

/// `parseNav(doc, resolve)`: the toc, page-list and landmarks lists;
/// `None` where it throws.
fn parse_nav(doc: &Document, path: &str) -> Option<NavLists> {
    let get = Getter::new(doc, NS_XHTML);
    fn parse_li(get: Getter, li: Node, path: &str, types: bool) -> Result<TocItem, ()> {
        let a = get.child(li, "a").or_else(|| get.child(li, "span"));
        let ol = get.child(li, "ol");
        let href = nav_href(a.and_then(|a| a.attribute("href")), path)?;
        let mut label = element_text(a);
        if label.is_empty() {
            label = a.and_then(|a| a.attribute("title")).unwrap_or_default().to_owned();
        }
        let subitems = parse_ol(get, ol, path, false)?.unwrap_or_default();
        let types = if types { a.and_then(|a| a.attribute((NS_EPUB, "type"))).map(split_space).unwrap_or_default() } else { Vec::new() };
        Ok(TocItem { label, href, subitems, types })
    }
    fn parse_ol(get: Getter, ol: Option<Node>, path: &str, types: bool) -> Result<Option<Vec<TocItem>>, ()> {
        let Some(ol) = ol else { return Ok(None) };
        get.children(ol, "li").into_iter().map(|li| parse_li(get, li, path, types)).collect::<Result<Vec<_>, _>>().map(Some)
    }
    let (mut toc, mut page_list, mut landmarks) = (None, None, None);
    for nav in get.descendants(doc, "nav") {
        let types = nav.attribute((NS_EPUB, "type")).map(split_space).unwrap_or_default();
        let has = |name: &str| types.iter().any(|t| t == name);
        let list = |types: bool| parse_ol(get, get.child(nav, "ol"), path, types);
        if has("toc") {
            if toc.is_none() {
                toc = list(false).ok()?;
            }
        } else if has("page-list") {
            if page_list.is_none() {
                page_list = list(false).ok()?;
            }
        } else if has("landmarks") {
            if landmarks.is_none() {
                landmarks = list(true).ok()?;
            }
        } else {
            list(false).ok()?;
        }
    }
    Some((toc, page_list, landmarks))
}

/// `parseNCX(doc, resolve)`: the toc and page list; `None` where it throws
/// (a `navPoint` without `content`, a malformed escape).
fn parse_ncx(doc: &Document, path: &str) -> Option<(Option<Vec<TocItem>>, Option<Vec<TocItem>>)> {
    let get = Getter::new(doc, NS_NCX);
    fn parse_item(get: Getter, el: Node, path: &str) -> Result<TocItem, ()> {
        let label = element_text(get.child(el, "navLabel"));
        let content = get.child(el, "content").ok_or(())?;
        let href = nav_href(content.attribute("src"), path)?;
        let subitems = if el.tag_name().name() == "navPoint" {
            get.children(el, "navPoint").into_iter().map(|child| parse_item(get, child, path)).collect::<Result<Vec<_>, _>>()?
        } else {
            Vec::new()
        };
        Ok(TocItem { label, href, subitems, types: Vec::new() })
    }
    let list =
        |el: Node, name: &str| get.children(el, name).into_iter().map(|item| parse_item(get, item, path)).collect::<Result<Vec<_>, _>>();
    let root = doc.root_element();
    let single = |container: &str, name: &str| match get.child(root, container) {
        Some(el) => list(el, name).map(Some),
        None => Ok(None),
    };
    let toc = single("navMap", "navPoint").ok()?;
    let page_list = single("pageList", "pageTarget").ok()?;
    for nav_list in get.children(root, "navList") {
        list(nav_list, "navTarget").ok()?;
    }
    Some((toc, page_list))
}
