//! One spine section as a Blitz document: parsed, sanitized, styled for the
//! reader, laid out as a single column and cut into pages.
//!
//! The Electron reader lays a section out in CSS columns (foliate-js's
//! paginator). Blitz has no multi-column fragmentation, so the section is
//! laid out once at the column's width and height (so `vh` units and the
//! paginator's image limits mean the same thing) and cut into column-high
//! slices between lines: never through a line or an image, keeping two lines
//! of a paragraph together at either side of a cut (CSS `orphans`/`widows`
//! default to 2, as Chromium applies them in columns), and dropping the
//! blank space a cut leaves at the top of the next page (margins are
//! truncated at unforced breaks). A spread shows consecutive slices side by
//! side, as columns do.

use crate::net::{BookNet, book_url};
use crate::text_map::{TextMap, layout_text};
use blitz_dom::node::NodeData;
use blitz_dom::{BaseDocument, DocumentConfig, FontContext, NodeId, QualName, local_name, ns};
use blitz_html::DocumentHtmlParser;
use blitz_traits::shell::{ColorScheme, Viewport};
use epub::cfi::Boundary;
use html5ever::tendril::TendrilSink as _;
use std::collections::HashMap;
use std::sync::Arc;

/// How a section is laid out and styled. Lengths in CSS pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub column_width: f32,
    pub column_height: f32,
    /// Device pixels per CSS pixel.
    pub scale: f32,
    /// Prepended to `<head>`: defaults the book's own CSS may override.
    pub before_css: String,
    /// Appended to `<head>`: the reader's overrides (book-styles.ts and the
    /// paginator's own rules).
    pub after_css: String,
    /// Word-beginning emphasis, applied to the DOM when the section loads.
    pub bionic: Option<epub::bionic::Strength>,
    pub dark: bool,
    /// The reading area (CSS pixels), which fixed-layout spreads are fitted
    /// into (`foliate-fxl` fills it).
    pub container: (f32, f32),
}

/// A page: the slice `[top, bottom)` of the section's single column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slice {
    pub top: f32,
    pub bottom: f32,
}

/// An inline formatting context's place in the section.
#[derive(Clone, Debug)]
pub struct Root {
    pub node: NodeId,
    /// The content box's origin (with Blitz's block offset), in the
    /// section's coordinates.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    /// Each line box's top and bottom.
    pub lines: Vec<(f32, f32)>,
}

pub struct Chapter {
    pub index: usize,
    pub href: String,
    pub doc: BaseDocument,
    pub layout: Layout,
    styles: Option<(NodeId, NodeId)>,
    pub pages: Vec<Slice>,
    pub roots: Vec<Root>,
    pub maps: HashMap<NodeId, TextMap>,
    /// Text node → its inline root.
    pub text_root: HashMap<NodeId, NodeId>,
    /// DOM pre-order positions.
    pub order: HashMap<NodeId, usize>,
    pub content_height: f32,
    /// Fixed-layout page size (`<meta name="viewport">`), when it has one.
    pub fixed_size: Option<(f32, f32)>,
    /// What this section has that the reader can't show as a browser
    /// would: scripts (never run), MathML (shown as text), vertical writing
    /// (shown horizontally).
    pub scripts: bool,
    pub math: bool,
    pub vertical: bool,
    /// The section reads right to left (`getDirection`: `dir` on the root
    /// or the body, or the body's computed direction).
    pub rtl: bool,
}

/// Book text is UTF-8 by default; UTF-16 with a byte order mark and the
/// Latin-1 family (declared in the XML declaration) are decoded too.
pub fn decode(source: &[u8]) -> String {
    if let Some(rest) = source.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if source.starts_with(&[0xff, 0xfe]) || source.starts_with(&[0xfe, 0xff]) {
        let little = source[0] == 0xff;
        let units: Vec<u16> = source[2..]
            .chunks_exact(2)
            .map(|pair| if little { u16::from_le_bytes([pair[0], pair[1]]) } else { u16::from_be_bytes([pair[0], pair[1]]) })
            .collect();
        return String::from_utf16_lossy(&units);
    }
    let head = String::from_utf8_lossy(&source[..source.len().min(200)]).to_ascii_lowercase();
    let latin1 = head.starts_with("<?xml")
        && ["iso-8859-1", "windows-1252", "latin1", "latin-1"]
            .iter()
            .any(|name| head.split("?>").next().is_some_and(|decl| decl.contains(name)));
    if latin1 && std::str::from_utf8(source).is_err() {
        return source.iter().map(|&b| b as char).collect();
    }
    String::from_utf8_lossy(source).into_owned()
}

fn html_name(local: &str) -> QualName {
    QualName::new(None, ns!(html), blitz_dom::LocalName::from(local))
}

/// An attribute's name (attributes have no namespace; an HTML-namespaced
/// name would add a second attribute rather than replace the parsed one).
fn attribute_name(local: &str) -> QualName {
    QualName::new(None, ns!(), blitz_dom::LocalName::from(local))
}

impl Chapter {
    /// Parses and lays out a section. `language`/`dir` are the book's, set on
    /// the root element when the section has none (view.js `#onLoad`).
    #[allow(clippy::too_many_arguments)]
    pub fn load(
        index: usize,
        href: &str,
        source: &[u8],
        net: Arc<BookNet>,
        fonts: &FontContext,
        language: Option<&str>,
        dir: Option<&str>,
        layout: Layout,
    ) -> Chapter {
        let started = std::time::Instant::now();
        crate::hyphenate::install();
        // `hyphens` and the break properties, which Stylo doesn't parse
        // (`crate::css`); CSS files are rewritten as they load.
        let text = crate::css::capture_style_elements(&decode(source)).into_owned();
        let lower = text.to_ascii_lowercase();
        let (scripts, math, vertical) = (lower.contains("<script"), lower.contains("<math"), crate::net::asks_vertical(lower.as_bytes()));
        let config = DocumentConfig {
            viewport: Some(viewport(&layout)),
            base_url: Some(book_url(href)),
            net_provider: Some(net),
            font_ctx: Some(fonts.clone()),
            ..Default::default()
        };
        let mut doc = BaseDocument::new(config);
        {
            let mut mutator = doc.mutate();
            let sink = DocumentHtmlParser::new(&mut mutator);
            // As the Electron reader loads sections: as HTML (security.ts
            // re-parses the sanitized markup as text/html).
            let opts = html5ever::ParseOpts {
                tree_builder: html5ever::tree_builder::TreeBuilderOpts {
                    scripting_enabled: false,
                    drop_doctype: true,
                    ..Default::default()
                },
                ..Default::default()
            };
            html5ever::parse_document(sink, opts).from_utf8().read_from(&mut text.as_bytes()).ok();
        }
        // Before sanitizing, which removes `<meta>`.
        let fixed_size = fixed_viewport(&doc);
        crate::sanitize::sanitize(&mut doc);
        capture_style_attributes(&mut doc);
        // Hyphenation's dictionary lookups start now, beside styling.
        if layout.after_css.contains("hyphens: auto") || lower.contains("hyphens") {
            let mut words = Vec::new();
            let mut stack = vec![doc.root_node().id];
            while let Some(id) = stack.pop() {
                let node = &doc.tree()[id];
                if let NodeData::Text(text) = &node.data {
                    crate::hyphenate::words_of(&text.content, &mut words);
                }
                stack.extend(node.children.iter().copied());
            }
            let lang = doc.tree()[doc.root_element().id]
                .attr(local_name!("lang"))
                .map(str::to_owned)
                .or(language.map(str::to_owned))
                .unwrap_or_else(|| "en".to_owned());
            crate::hyphenate::warm(&lang, words);
        }
        let root = doc.root_element().id;
        let missing = |name| doc.tree()[root].attr(blitz_dom::LocalName::from(name)).is_none_or(str::is_empty);
        let (no_lang, no_dir) = (missing("lang"), missing("dir"));
        {
            let mut mutator = doc.mutate();
            if let Some(language) = language.filter(|_| no_lang) {
                mutator.set_attribute(root, attribute_name("lang"), language);
            }
            let cjk = language.is_some_and(|l| matches!(l.split('-').next().unwrap_or(""), "zh" | "ja" | "ko"));
            if let Some(dir) = dir.filter(|d| no_dir && !cjk && !d.is_empty()) {
                mutator.set_attribute(root, attribute_name("dir"), dir);
            }
        }
        let mut chapter = Chapter {
            index,
            href: href.to_owned(),
            doc,
            layout: layout.clone(),
            styles: None,
            pages: Vec::new(),
            roots: Vec::new(),
            maps: HashMap::new(),
            text_root: HashMap::new(),
            order: HashMap::new(),
            content_height: 0.,
            fixed_size,
            scripts,
            math,
            vertical,
            rtl: false,
        };
        chapter.install_styles();
        chapter.resolve();
        if let Some(strength) = layout.bionic {
            if crate::bionic::apply(&mut chapter.doc, strength) {
                chapter.resolve();
            }
        }
        chapter.rtl = reads_rtl(&chapter.doc);
        chapter.index_layout();
        log::debug!("epub: section {index} laid out in {:.1} ms, {} pages", started.elapsed().as_secs_f64() * 1e3, chapter.pages.len());
        chapter
    }

    /// Applies new styles or dimensions and lays the section out again.
    /// (A change of word-beginning emphasis reloads the section instead.)
    pub fn relayout(&mut self, layout: Layout) {
        let styles_changed = layout.before_css != self.layout.before_css || layout.after_css != self.layout.after_css;
        self.doc.set_viewport(viewport(&layout));
        self.layout = layout;
        if styles_changed {
            self.install_styles();
        }
        self.resolve();
        self.index_layout();
    }

    fn install_styles(&mut self) {
        let head = self.doc.find_head_node().map(|node| node.id);
        let Some(head) = head else { return };
        let mut mutator = self.doc.mutate();
        if let Some((before, after)) = self.styles.take() {
            mutator.remove_and_drop_node(before);
            mutator.remove_and_drop_node(after);
        }
        let style = |mutator: &mut blitz_dom::DocumentMutator, css: &str| {
            let element = mutator.create_element(html_name("style"), Vec::new());
            let text = mutator.create_text_node(css);
            mutator.append_children(element, &[text]);
            element
        };
        let before_css = format!("{}{}", crate::css::BREAK_RESET, crate::css::capture(&self.layout.before_css));
        let before = style(&mut mutator, &before_css);
        let after = style(&mut mutator, &crate::css::capture(&self.layout.after_css));
        mutator.prepend_nodes(head, &[before]);
        mutator.append_children(head, &[after]);
        drop(mutator);
        self.styles = Some((before, after));
    }

    fn resolve(&mut self) {
        // Resources arrive synchronously from the archive; a few passes let
        // stylesheets, their imports and fonts land.
        for _ in 0..4 {
            self.doc.resolve(0.);
            if !self.doc.has_pending_critical_resources() {
                break;
            }
        }
        self.doc.resolve(0.);
    }

    /// Records each inline root's lines and text map, then paginates.
    fn index_layout(&mut self) {
        self.roots.clear();
        self.maps.clear();
        self.text_root.clear();
        self.order = crate::dom::document_order(&self.doc);
        let mut stack = vec![self.doc.root_element().id];
        let mut replaced: Vec<(f32, f32)> = Vec::new();
        let mut forced: Vec<f32> = Vec::new();
        let mut bottom: f32 = 0.;
        while let Some(id) = stack.pop() {
            let node = &self.doc.tree()[id];
            if let Some(rect) = self.doc.get_client_bounding_rect(id) {
                // Forced column breaks (`crate::css`): before the box's
                // margin, which a forced break keeps, or after its own.
                if node.is_element()
                    && let Some(style) = node.primary_styles()
                {
                    let margin = node.final_layout().margin;
                    if forced_break(&style, "sb-break-before") {
                        forced.push(rect.y as f32 - margin.top);
                    }
                    if forced_break(&style, "sb-break-after") {
                        forced.push((rect.y + rect.height) as f32 + margin.bottom);
                    }
                }
                // Content ends with the last line, image or empty box (a
                // rule, a spacer); containers' trailing margins and the
                // root's viewport height make no page of their own.
                let leaf = node.layout_children.borrow().as_ref().is_none_or(|children| children.is_empty());
                if node.is_element() && leaf && !node.flags.is_inline_root() && rect.height > 0. {
                    bottom = bottom.max((rect.y + rect.height) as f32);
                }
                if let NodeData::Element(element) = &node.data
                    && matches!(&*element.name.local, "img" | "svg" | "video" | "canvas")
                    && rect.height > 0.
                {
                    replaced.push((rect.y as f32, (rect.y + rect.height) as f32));
                    continue;
                }
            }
            if node.flags.is_inline_root()
                && let Some(text_layout) = node.element_data().and_then(|data| data.inline_layout_data.as_ref())
                && let Some(rect) = self.doc.get_client_bounding_rect(id)
            {
                let layout = node.final_layout();
                let scale = text_layout.layout.scale().max(0.01);
                let x = rect.x as f32 + layout.padding.left + layout.border.left;
                let y = rect.y as f32 + layout.padding.top + layout.border.top + text_layout.block_offset;
                let lines = text_layout
                    .layout
                    .lines()
                    .map(|line| {
                        let metrics = line.metrics();
                        (y + metrics.block_min_coord / scale, y + metrics.block_max_coord / scale)
                    })
                    .collect::<Vec<_>>();
                if let Some(&(_, last)) = lines.last() {
                    bottom = bottom.max(last);
                }
                let width = layout.content_box_width();
                self.roots.push(Root { node: id, x, y, width, lines });
                let map = TextMap::build(&self.doc, id);
                for text in &map.nodes {
                    self.text_root.insert(text.node, id);
                }
                self.maps.insert(id, map);
            }
            if let Some(children) = node.layout_children.borrow().as_ref() {
                stack.extend(children.iter().rev().copied());
            }
        }
        self.roots.sort_by(|a, b| a.y.total_cmp(&b.y));
        self.content_height = bottom;
        self.pages = match self.fixed_size {
            // A fixed-layout page is one page, whatever it holds.
            Some((_, height)) if self.layout.column_height == height => vec![Slice { top: 0., bottom: height }],
            _ => {
                // `NOTOLIBRA_EPUB_NO_BREAKS` ignores forced breaks (to compare).
                if std::env::var_os("NOTOLIBRA_EPUB_NO_BREAKS").is_some() {
                    forced.clear();
                }
                forced.sort_by(f32::total_cmp);
                paginate(&self.roots, &replaced, &forced, bottom, self.layout.column_height)
            }
        };
    }

    /// The text of a text node.
    pub fn text(&self, node: NodeId) -> Option<&str> {
        match &self.doc.tree()[node].data {
            NodeData::Text(text) => Some(&text.content),
            _ => None,
        }
    }

    /// The root and laid-out byte offset of a DOM text position.
    pub fn layout_offset(&self, node: NodeId, unit: usize) -> Option<(NodeId, usize)> {
        let root = *self.text_root.get(&node)?;
        Some((root, self.maps.get(&root)?.to_layout(node, unit)?))
    }

    fn root(&self, node: NodeId) -> Option<&Root> {
        self.roots.iter().find(|root| root.node == node)
    }

    fn parley(&self, root: NodeId) -> Option<&parley::Layout<blitz_dom::node::TextBrush>> {
        self.doc.tree()[root].element_data()?.inline_layout_data.as_ref().map(|data| &data.layout)
    }

    /// The line box (top, bottom) holding a laid-out offset.
    pub fn line_at(&self, root: NodeId, byte: usize) -> Option<(f32, f32)> {
        let layout = self.parley(root)?;
        let info = self.root(root)?;
        let index = layout.lines().position(|line| line.text_range().end > byte).unwrap_or(layout.len().saturating_sub(1));
        info.lines.get(index).copied()
    }

    /// A text position as the DOM sees it, moved into text when it names an
    /// element (`(element, child index)`), as the browser would place a
    /// caret there: the first text at or after it, else the last before.
    pub fn text_boundary(&self, boundary: Boundary<NodeId>, forward: bool) -> Option<(NodeId, usize)> {
        let tree = self.doc.tree();
        if matches!(tree[boundary.node].data, NodeData::Text(_)) {
            return Some((boundary.node, boundary.offset));
        }
        let children = &tree[boundary.node].children;
        let start = if boundary.offset < children.len() { Some(children[boundary.offset]) } else { None };
        // Text nodes in document order, from the boundary.
        let mut texts: Vec<(usize, NodeId)> = self.text_root.keys().filter_map(|&node| Some((*self.order.get(&node)?, node))).collect();
        texts.sort();
        let anchor = match start {
            Some(child) => *self.order.get(&child)?,
            None => {
                // After the last child: just past the element's subtree.
                let mut last = boundary.node;
                while let Some(&child) = tree[last].children.last() {
                    last = child;
                }
                self.order.get(&last)? + 1
            }
        };
        if forward {
            texts
                .iter()
                .find(|(order, _)| *order >= anchor)
                .map(|&(_, node)| (node, 0))
                .or_else(|| texts.last().map(|&(_, node)| (node, self.unit_len(node))))
        } else {
            texts
                .iter()
                .rev()
                .find(|(order, _)| *order < anchor)
                .map(|&(_, node)| (node, self.unit_len(node)))
                .or_else(|| texts.first().map(|&(_, node)| (node, 0)))
        }
    }

    fn unit_len(&self, node: NodeId) -> usize {
        self.text(node).map_or(0, |text| text.encode_utf16().count())
    }

    /// The vertical position of a boundary: its line's top, or an element's
    /// top edge.
    pub fn boundary_y(&self, boundary: Boundary<NodeId>) -> Option<f32> {
        let element = &self.doc.tree()[boundary.node];
        if element.is_element() && !element.flags.is_inline_root() {
            // An element with its own box (an image, a block) is its own place.
            if boundary.offset == 0
                && let Some(rect) = self.doc.get_client_bounding_rect(boundary.node)
                && rect.height > 0.
                && !self.text_root.values().any(|&root| root == boundary.node)
            {
                return Some(rect.y as f32);
            }
        }
        let (node, unit) = self.text_boundary(boundary, true)?;
        let (root, byte) = self.layout_offset(node, unit)?;
        self.line_at(root, byte).map(|(top, _)| top)
    }

    /// The page holding vertical position `y`.
    pub fn page_at(&self, y: f32) -> usize {
        self.pages.iter().rposition(|page| page.top <= y + 0.5).unwrap_or(0)
    }

    /// Text runs of a range: for each inline root it touches, the laid-out
    /// byte range, in document order.
    pub fn range_runs(&self, start: (NodeId, usize), end: (NodeId, usize)) -> Vec<(NodeId, usize, usize)> {
        let (Some(&a), Some(&b)) = (self.order.get(&start.0), self.order.get(&end.0)) else { return Vec::new() };
        let mut runs: Vec<(NodeId, usize, usize)> = Vec::new();
        let mut texts: Vec<(usize, NodeId)> = self
            .text_root
            .keys()
            .filter_map(|&node| self.order.get(&node).map(|&o| (o, node)))
            .filter(|&(o, _)| o >= a && o <= b)
            .collect();
        texts.sort();
        for (_, node) in texts {
            let Some(&root) = self.text_root.get(&node) else { continue };
            let Some(map) = self.maps.get(&root) else { continue };
            let from = if node == start.0 { start.1 } else { 0 };
            let to = if node == end.0 { end.1 } else { self.unit_len(node) };
            let (Some(x), Some(y)) = (map.to_layout(node, from), map.to_layout(node, to)) else { continue };
            if y <= x {
                continue;
            }
            match runs.last_mut() {
                Some(run) if run.0 == root => {
                    run.1 = run.1.min(x);
                    run.2 = run.2.max(y);
                }
                _ => runs.push((root, x, y)),
            }
        }
        runs
    }

    /// Rectangles covering a range's text, in section coordinates.
    pub fn range_rects(&self, start: (NodeId, usize), end: (NodeId, usize)) -> Vec<Rect> {
        let mut rects = Vec::new();
        for (root, from, to) in self.range_runs(start, end) {
            let (Some(layout), Some(info)) = (self.parley(root), self.root(root)) else { continue };
            let scale = layout.scale().max(0.01);
            let anchor = parley::Cursor::from_byte_index(layout, from, parley::Affinity::Downstream);
            let focus = parley::Cursor::from_byte_index(layout, to, parley::Affinity::Upstream);
            let text = layout_text(&self.doc, root);
            for (mut bounds, line_index) in parley::Selection::new(anchor, focus).geometry(layout) {
                // A line the range runs past ends where its text does.
                // Parley stops short: a middle line at its width before
                // justification, the first at its last glyph, without the
                // hyphen a broken word ends with (`paint_hyphens`).
                if let Some(line) = layout.get(line_index)
                    && to >= line.text_range().end
                    && let Some(end) = line_visible_end(&line, text)
                    && end > bounds.x0
                {
                    bounds.x1 = end;
                }
                rects.push(Rect {
                    x: info.x + bounds.x0 as f32 / scale,
                    y: info.y + bounds.y0 as f32 / scale,
                    width: (bounds.x1 - bounds.x0) as f32 / scale,
                    height: (bounds.y1 - bounds.y0) as f32 / scale,
                });
            }
        }
        rects
    }

    /// A range's text as a selection reads (`Selection.toString()`):
    /// collapsed white space, a line break between paragraphs.
    pub fn range_text(&self, start: (NodeId, usize), end: (NodeId, usize), separator: &str) -> String {
        let mut parts = Vec::new();
        for (root, from, to) in self.range_runs(start, end) {
            if let Some(text) = layout_text(&self.doc, root) {
                let from = floor_char(text, from);
                let to = floor_char(text, to);
                // Without soft hyphens and word joiners (the reader's, laid-out
                // only, and the book's).
                parts.push(text[from..to].replace(['\u{AD}', '\u{2060}'], ""));
            }
        }
        parts.join(separator)
    }

    /// The text position nearest a point (section coordinates): in the
    /// line under it, or the closest line when it's between paragraphs.
    pub fn position_at(&self, x: f32, y: f32) -> Option<(NodeId, usize)> {
        let root =
            self.roots.iter().filter(|root| !root.lines.is_empty()).min_by(|a, b| distance(a, x, y).total_cmp(&distance(b, x, y)))?;
        let layout = self.parley(root.node)?;
        let scale = layout.scale();
        let (cluster, side) = parley::Cluster::from_point(layout, (x - root.x) * scale, (y - root.y) * scale)?;
        let range = cluster.text_range();
        let byte = if (side == parley::ClusterSide::Left) != cluster.is_rtl() { range.start } else { range.end };
        self.maps.get(&root.node)?.to_dom(byte)
    }

    /// The word around a point, for double-click selection.
    pub fn word_at(&self, x: f32, y: f32) -> Option<((NodeId, usize), (NodeId, usize))> {
        use unicode_segmentation::UnicodeSegmentation as _;
        // The character under the pointer, not the nearest caret position
        // (which, past a word's middle, is already its end).
        let root =
            self.roots.iter().filter(|root| !root.lines.is_empty()).min_by(|a, b| distance(a, x, y).total_cmp(&distance(b, x, y)))?.node;
        let info = self.root(root)?;
        let layout = self.parley(root)?;
        let scale = layout.scale();
        let (cluster, _) = parley::Cluster::from_point(layout, (x - info.x) * scale, (y - info.y) * scale)?;
        let byte = cluster.text_range().start;
        let text = layout_text(&self.doc, root)?;
        let map = self.maps.get(&root)?;
        for (start, word) in text.split_word_bound_indices() {
            let end = start + word.len();
            if byte < end || end == text.len() {
                if word.trim().is_empty() {
                    return None;
                }
                return Some((map.to_dom(start)?, map.to_dom(end)?));
            }
        }
        None
    }

    /// The link (`a[href]`) at a point, if any.
    pub fn link_at(&self, x: f32, y: f32) -> Option<String> {
        let mut node = self
            .position_at(x, y)
            .filter(|_| self.on_text(x, y))
            .map(|(node, _)| node)
            .or_else(|| self.doc.hit(x, y).map(|hit| hit.node_id))?;
        loop {
            let data = &self.doc.tree()[node];
            if let NodeData::Element(element) = &data.data
                && &*element.name.local == "a"
                && let Some(href) = element.attr(local_name!("href"))
            {
                return Some(href.to_owned());
            }
            node = data.parent?;
        }
    }

    /// Whether a point is on a line's text (not in a margin beside it).
    pub fn on_text(&self, x: f32, y: f32) -> bool {
        self.roots.iter().any(|root| {
            root.lines.iter().any(|&(top, bottom)| y >= top && y < bottom) && {
                let Some(layout) = self.parley(root.node) else { return false };
                let scale = layout.scale();
                layout.lines().any(|line| {
                    let m = line.metrics();
                    let left = root.x + m.offset / scale;
                    let top = root.y + m.block_min_coord / scale;
                    let bottom = root.y + m.block_max_coord / scale;
                    y >= top && y < bottom && x >= left && x <= left + m.advance / scale
                })
            }
        })
    }

    /// The vertical position of the element with this id (or `name`), for
    /// fragment links.
    pub fn fragment_y(&self, fragment: &str) -> Option<f32> {
        let node = self.doc.get_fragment_target(fragment)?;
        self.boundary_y(Boundary { node, offset: 0 })
    }

    /// Paints page `index` into a fresh scene, shifted to its top and
    /// clipped at its bottom.
    pub fn paint(&mut self, index: usize, scene: &mut anyrender::Scene) {
        let Some(page) = self.pages.get(index).copied() else { return };
        let scale = self.layout.scale as f64;
        let width = (self.layout.column_width * self.layout.scale).ceil() as u32;
        let height = (self.layout.column_height * self.layout.scale).ceil() as u32;
        self.doc.set_viewport_scroll(blitz_dom::Point { x: 0., y: page.top as f64 });
        use anyrender::PaintScene as _;
        let clip = kurbo::Rect::new(-4. * scale, 0., width as f64 + 4. * scale, ((page.bottom - page.top) as f64 * scale).ceil());
        scene.push_clip_layer(peniko::Fill::NonZero, kurbo::Affine::IDENTITY, &clip);
        blitz_paint::paint_scene(scene, &mut self.doc, scale, width, height, 0, 0);
        self.paint_hyphens(page, scene);
        scene.pop_layer();
        self.doc.set_viewport_scroll(blitz_dom::Point { x: 0., y: 0. });
    }

    /// The hyphens of the page's hyphenated lines (`crate::hyphenate`):
    /// after the line's last glyph, in its run's font, size and colour.
    fn paint_hyphens(&self, page: Slice, scene: &mut anyrender::Scene) {
        use anyrender::PaintScene as _;
        let scale = self.layout.scale;
        for root in &self.roots {
            let (Some(&(first, _)), Some(&(_, last))) = (root.lines.first(), root.lines.last()) else { continue };
            if last <= page.top || first >= page.bottom {
                continue;
            }
            let Some(text) = layout_text(&self.doc, root.node) else { continue };
            if !text.contains('\u{AD}') {
                continue;
            }
            let Some(layout) = self.parley(root.node) else { continue };
            for (index, line) in layout.lines().enumerate() {
                let Some(&(top, bottom)) = root.lines.get(index) else { break };
                if top < page.top - 0.5 || bottom > page.bottom + 0.5 {
                    continue;
                }
                let end = line.text_range().end;
                if !matches!(line.break_reason(), parley::BreakReason::Regular | parley::BreakReason::Emergency)
                    || !text.get(..end).is_some_and(|before| before.ends_with('\u{AD}'))
                {
                    continue;
                }
                let Some(run) = line
                    .items()
                    .filter_map(|item| match item {
                        parley::PositionedLayoutItem::GlyphRun(run) => Some(run),
                        _ => None,
                    })
                    .last()
                else {
                    continue;
                };
                if run.run().is_rtl() {
                    continue;
                }
                let font = run.run().font();
                let size = run.run().font_size();
                let Some(glyph) = hyphen_glyph(font) else { continue };
                let x = run.positioned_glyphs().map(|g| g.x + g.advance).fold(run.offset(), f32::max);
                let color = self.doc.get_node(run.style().brush.id).and_then(|node| node.primary_styles()).map(|style| {
                    let [r, g, b, a] = *style.get_inherited_text().color.to_color_space(style::color::ColorSpace::Srgb).raw_components();
                    peniko::Color::new([r, g, b, a])
                });
                let Some(color) = color else { continue };
                let coords: &[i16] = &[];
                scene.draw_glyphs(
                    font,
                    size,
                    true,
                    coords,
                    kurbo::Vec2::ZERO,
                    peniko::Fill::NonZero,
                    &anyrender::Paint::from(color),
                    1.0,
                    kurbo::Affine::translate((root.x as f64 * scale as f64, (root.y - page.top) as f64 * scale as f64)),
                    None,
                    std::iter::once(anyrender::Glyph { id: glyph, x, y: run.baseline() }),
                );
            }
        }
    }

    /// The visible range of pages `[first, last]`: `getVisibleRange`, with
    /// the paginator's horizontal columns as vertical slices. Elements count
    /// when they're wholly on the pages, text when any of it is.
    pub fn visible_range(&self, first: usize, last: usize) -> Option<(Boundary<NodeId>, Boundary<NodeId>)> {
        let start = self.pages.get(first)?.top;
        let end = self.pages.get(last.min(self.pages.len().saturating_sub(1)))?.bottom;
        let body = self.doc.find_body_node()?.id;
        let mut found: Vec<NodeId> = Vec::new();
        let mut stack: Vec<NodeId> = self.doc.tree()[body].children.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            let node = &self.doc.tree()[id];
            match &node.data {
                NodeData::Element(element) => {
                    if matches!(&*element.name.local, "script" | "style") {
                        continue;
                    }
                    let display_none =
                        node.primary_styles().is_some_and(|style| style.clone_display() == style::values::computed::Display::None);
                    if display_none {
                        continue;
                    }
                    // Elements without a box of their own here (table rows,
                    // `display: contents`) say nothing about their content.
                    let rect = self.doc.get_client_bounding_rect(id).filter(|rect| rect.height > 0.);
                    if let Some(rect) = rect {
                        let (top, bottom) = (rect.y as f32, (rect.y + rect.height) as f32);
                        if bottom < start || top > end {
                            continue;
                        }
                        if top >= start && bottom <= end {
                            found.push(id);
                        }
                    }
                    stack.extend(node.children.iter().rev().copied());
                }
                NodeData::Text(text) => {
                    if text.content.trim().is_empty() {
                        continue;
                    }
                    let units = text.content.encode_utf16().count();
                    let rects = self.range_rects((id, 0), (id, units));
                    let (top, bottom) = rects.iter().fold((f32::MAX, f32::MIN), |(t, b), r| (t.min(r.y), b.max(r.y + r.height)));
                    if !rects.is_empty() && bottom >= start && top <= end {
                        found.push(id);
                    }
                }
                _ => {}
            }
        }
        let from = *found.first()?;
        let to = *found.last()?;
        let start_offset = self.visibility_change(from, start);
        let end_offset = self.visibility_change(to, end);
        Some((Boundary { node: from, offset: start_offset }, Boundary { node: to, offset: end_offset }))
    }

    /// The first unit of a text node on a line at or below `y` (elements: 0).
    fn visibility_change(&self, node: NodeId, y: f32) -> usize {
        let Some(text) = self.text(node) else { return 0 };
        let units = text.encode_utf16().count();
        let Some(&root) = self.text_root.get(&node) else { return 0 };
        let Some(map) = self.maps.get(&root) else { return 0 };
        for unit in 0..units {
            let Some(byte) = map.to_layout(node, unit) else { continue };
            if let Some((top, _)) = self.line_at(root, byte)
                && top >= y - 0.5
            {
                return unit;
            }
        }
        units
    }

    /// The first words on pages `[first, last]` (engine.ts `openingWords`):
    /// up to 40 words, a space between paragraphs.
    pub fn opening_words(&self, range: (Boundary<NodeId>, Boundary<NodeId>), limit: usize) -> String {
        let (Some(start), Some(end)) = (self.text_boundary(range.0, true), self.text_boundary(range.1, false)) else {
            return String::new();
        };
        let text = self.range_text(start, end, " ");
        text.split_whitespace().take(limit + 1).collect::<Vec<_>>().join(" ")
    }
}

/// Where a left-to-right line's text visibly ends, in layout units: after
/// justification and the hyphen of a broken word, before the white space
/// hanging past the edge. `None` for right-to-left lines.
fn line_visible_end(line: &parley::Line<'_, blitz_dom::node::TextBrush>, text: Option<&str>) -> Option<f64> {
    let runs: Vec<_> = line
        .items()
        .filter_map(|item| match item {
            parley::PositionedLayoutItem::GlyphRun(run) => Some(run),
            _ => None,
        })
        .collect();
    let last = runs.last()?;
    if runs.iter().any(|run| run.run().is_rtl()) {
        return None;
    }
    let metrics = line.metrics();
    let mut end = runs.iter().map(|run| run.offset() + run.advance()).fold(f32::MIN, f32::max) - metrics.hanging_advance;
    let end_byte = line.text_range().end;
    if matches!(line.break_reason(), parley::BreakReason::Regular | parley::BreakReason::Emergency)
        && text.and_then(|text| text.get(..end_byte)).is_some_and(|before| before.ends_with('\u{AD}'))
    {
        end += parley::hyphen_advance(last.run().font(), last.run().font_size());
    }
    Some(end as f64)
}

fn floor_char(text: &str, mut byte: usize) -> usize {
    byte = byte.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

fn distance(root: &Root, x: f32, y: f32) -> f32 {
    let top = root.lines.first().map_or(root.y, |l| l.0);
    let bottom = root.lines.last().map_or(root.y, |l| l.1);
    let dy = if y < top {
        top - y
    } else if y > bottom {
        y - bottom
    } else {
        0.
    };
    let dx = if x < root.x {
        root.x - x
    } else if x > root.x + root.width {
        x - root.x - root.width
    } else {
        0.
    };
    dy * 4. + dx
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

fn viewport(layout: &Layout) -> Viewport {
    Viewport::new(
        (layout.column_width * layout.scale).ceil() as u32,
        (layout.column_height * layout.scale).ceil() as u32,
        layout.scale,
        if layout.dark { ColorScheme::Dark } else { ColorScheme::Light },
    )
}

/// `<meta name="viewport" content="width=…, height=…">`, as fixed-layout
/// books give their page size.
fn fixed_viewport(doc: &BaseDocument) -> Option<(f32, f32)> {
    let mut stack = vec![doc.root_node().id];
    while let Some(id) = stack.pop() {
        let node = &doc.tree()[id];
        if let NodeData::Element(element) = &node.data
            && &*element.name.local == "meta"
            && element.attr(local_name!("name")).is_some_and(|name| name.eq_ignore_ascii_case("viewport"))
        {
            let content = element.attr(local_name!("content"))?;
            let value = |key: &str| {
                content.split([',', ';']).find_map(|part| {
                    let (k, v) = part.split_once('=')?;
                    (k.trim().eq_ignore_ascii_case(key)).then(|| v.trim().parse::<f32>().ok()).flatten()
                })
            };
            return Some((value("width")?, value("height")?));
        }
        stack.extend(node.children.iter().copied());
    }
    None
}

/// Cuts a single column into pages of `height` between unbreakable boxes
/// (lines, images): each page ends at the top of the first box that would
/// cross its bottom edge, moved up so two lines of a paragraph stay
/// together on either side, and the next page starts at the next box.
pub fn paginate(roots: &[Root], replaced: &[(f32, f32)], forced: &[f32], content_height: f32, height: f32) -> Vec<Slice> {
    let height = height.max(1.);
    // Boxes, each with its paragraph (for orphans and widows).
    let mut boxes: Vec<(f32, f32, Option<(usize, usize)>)> = Vec::new();
    for (index, root) in roots.iter().enumerate() {
        for (line, &(top, bottom)) in root.lines.iter().enumerate() {
            boxes.push((top, bottom, Some((index, line))));
        }
    }
    for &(top, bottom) in replaced {
        boxes.push((top, bottom, None));
    }
    boxes.sort_by(|a, b| a.0.total_cmp(&b.0));
    // A forced break before the first content (the section's own start)
    // makes no empty page.
    let first = boxes.first().map_or(0., |b| b.0);
    let forced: Vec<f32> = forced.iter().copied().filter(|&at| at > first + 0.5).collect();
    let mut pages = Vec::new();
    let mut top: f32 = 0.;
    let end = content_height.max(boxes.iter().map(|b| b.1).fold(0., f32::max));
    let mut guard = 0;
    while top < end - 0.5 && guard < 100_000 {
        guard += 1;
        let limit = top + height;
        // The first box crossing the page's bottom edge.
        let crossing = boxes.iter().filter(|b| b.0 >= top - 0.5 && b.1 > limit + 0.5 && b.0 < limit).min_by(|a, b| a.0.total_cmp(&b.0));
        let mut cut = match crossing {
            Some(&(start, _, Some((root, line)))) => {
                let lines = &roots[root].lines;
                // The paragraph's first line on this page.
                let first_here = lines.iter().position(|l| l.0 >= top - 0.5).unwrap_or(line).min(line);
                let mut next = line;
                // Widows: at least two lines go to the next page.
                if lines.len() - next < 2 && next > first_here {
                    next -= 1;
                }
                // Orphans: at least two lines stay, or none.
                if next > first_here && next - first_here < 2 {
                    next = first_here;
                }
                let candidate = lines[next].0;
                if candidate > top + 0.5 { candidate } else { start }
            }
            Some(&(start, _, None)) => start,
            None => limit,
        };
        if cut <= top + 0.5 {
            // A box taller than a page: cut through it.
            cut = limit;
        }
        let cut = cut.min(end).max(top + 1.);
        // A forced break before the cut ends the page there, and the next
        // page starts right at it (margins after a forced break are kept).
        if let Some(&at) = forced.iter().find(|&&at| at > top + 0.5 && at < cut - 0.5 && at < end - 0.5) {
            pages.push(Slice { top, bottom: at });
            top = at;
            continue;
        }
        pages.push(Slice { top, bottom: cut });
        // The next page starts at the next box, past the space left at the cut.
        let next = boxes.iter().map(|b| b.0).filter(|&t| t >= cut - 0.5).fold(f32::MAX, f32::min);
        top = if next < f32::MAX && next < cut + height { next.max(cut) } else { cut };
    }
    if pages.is_empty() {
        pages.push(Slice { top: 0., bottom: height });
    }
    pages
}

/// The glyph of the hyphen at a hyphenated break: U+2010 HYPHEN when the
/// font has it, else U+002D (Chromium's `HyphenString`; the vendored
/// Parley measures the same glyph).
fn hyphen_glyph(font: &peniko::FontData) -> Option<u32> {
    use skrifa::MetadataProvider as _;
    let font = skrifa::FontRef::from_index(font.data.data(), font.index).ok()?;
    let charmap = font.charmap();
    charmap.map('\u{2010}').or_else(|| charmap.map('-')).map(|glyph| glyph.to_u32())
}

/// `paginator.js`'s `getDirection`, for right-to-left.
fn reads_rtl(doc: &BaseDocument) -> bool {
    let rtl = |id: NodeId| doc.tree()[id].attr(local_name!("dir")).is_some_and(|dir| dir.eq_ignore_ascii_case("rtl"));
    if rtl(doc.root_element().id) {
        return true;
    }
    let Some(body) = doc.find_body_node().map(|node| node.id) else { return false };
    rtl(body) || doc.tree()[body].primary_styles().is_some_and(|style| style.clone_direction() == style::computed_values::direction::T::Rtl)
}

/// Whether a computed style forces a column break (`--sb-break-before`
/// or `--sb-break-after` is `column`; [`crate::css`]).
fn forced_break(style: &style::properties::ComputedValues, name: &str) -> bool {
    let name = style::Atom::from(name);
    style
        .custom_properties()
        .inherited
        .get(&name)
        .and_then(|value| value.as_universal())
        .is_some_and(|value| value.css.trim().eq_ignore_ascii_case("column"))
}

/// `style` attributes, with the properties Stylo doesn't parse carried as
/// custom properties (`crate::css::capture`).
fn capture_style_attributes(doc: &mut BaseDocument) {
    let mut changes = Vec::new();
    let mut stack = vec![doc.root_node().id];
    while let Some(id) = stack.pop() {
        let node = &doc.tree()[id];
        if let NodeData::Element(element) = &node.data
            && let Some(value) = element.attr(local_name!("style"))
            && let std::borrow::Cow::Owned(rewritten) = crate::css::capture(value)
        {
            changes.push((id, rewritten));
        }
        stack.extend(node.children.iter().copied());
    }
    if changes.is_empty() {
        return;
    }
    let mut mutator = doc.mutate();
    for (id, value) in changes {
        mutator.set_attribute(id, attribute_name("style"), &value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(lines: &[(f32, f32)]) -> Root {
        Root { node: NodeId::default(), x: 0., y: 0., width: 100., lines: lines.to_vec() }
    }

    #[test]
    fn pages_end_between_lines() {
        let lines: Vec<(f32, f32)> = (0..30).map(|i| (i as f32 * 20., i as f32 * 20. + 20.)).collect();
        let pages = paginate(&[root(&lines)], &[], &[], 600., 210.);
        assert_eq!(pages[0], Slice { top: 0., bottom: 200. });
        assert_eq!(pages[1].top, 200.);
        assert!(pages.iter().all(|p| p.bottom - p.top <= 210.));
        assert_eq!(pages.last().unwrap().bottom, 600.);
    }

    #[test]
    fn two_lines_stay_together() {
        // Paragraph A fills most of the page; B's first line would be alone.
        let a: Vec<(f32, f32)> = (0..9).map(|i| (i as f32 * 20., i as f32 * 20. + 20.)).collect();
        let b: Vec<(f32, f32)> = (0..5).map(|i| (190. + i as f32 * 20., 210. + i as f32 * 20.)).collect();
        let pages = paginate(&[root(&a), root(&b)], &[], &[], 290., 215.);
        assert_eq!(pages[0].bottom, 190., "{pages:?}");
    }

    #[test]
    fn images_move_whole_and_tall_ones_are_cut() {
        let lines: Vec<(f32, f32)> = (0..5).map(|i| (i as f32 * 20., i as f32 * 20. + 20.)).collect();
        let pages = paginate(&[root(&lines)], &[(100., 300.)], &[], 300., 250.);
        assert_eq!(pages[0].bottom, 100.);
        assert_eq!(pages[1], Slice { top: 100., bottom: 300. });
        let pages = paginate(&[], &[(0., 900.)], &[], 900., 400.);
        assert_eq!(pages.len(), 3);
    }

    #[test]
    fn forced_breaks_end_pages_early() {
        let lines: Vec<(f32, f32)> = (0..30).map(|i| (i as f32 * 20., i as f32 * 20. + 20.)).collect();
        let pages = paginate(&[root(&lines)], &[], &[0., 90., 400.], 600., 210.);
        // None at the very start; a break at 90 and at 400; the rest as before.
        assert_eq!(pages[0], Slice { top: 0., bottom: 90. });
        assert_eq!(pages[1].top, 90.);
        assert!(pages.iter().any(|p| p.top == 400.), "{pages:?}");
        assert!(pages.iter().all(|p| p.bottom <= 400. || p.top >= 400.), "{pages:?}");
    }

    #[test]
    fn decodes_book_text() {
        assert_eq!(decode(b"\xef\xbb\xbfhi"), "hi");
        assert_eq!(decode(&[0xff, 0xfe, b'h', 0, b'i', 0]), "hi");
        assert_eq!(
            decode(b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><p>caf\xe9</p>"),
            "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><p>caf\u{e9}</p>"
        );
    }
}
