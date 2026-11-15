//! A small mutable DOM for article HTML: parsed by html5ever as DOMParser
//! parses `text/html` (scripting off, so `<noscript>` holds markup), then
//! edited in place by the sanitizer and Turndown's whitespace pass, which
//! remove, unwrap and rewrite nodes the way the browser's DOM lets them.

use html5ever::tendril::TendrilSink as _;
use markup5ever_rcdom::{Handle, NodeData, RcDom};

pub type Id = usize;

#[derive(Clone, Debug)]
pub enum Data {
    Root,
    /// Lower-case local name and attributes, in order.
    Element {
        name: String,
        attrs: Vec<(String, String)>,
    },
    Text(String),
}

#[derive(Clone, Debug)]
pub struct Node {
    pub data: Data,
    pub parent: Option<Id>,
    pub first: Option<Id>,
    pub last: Option<Id>,
    pub prev: Option<Id>,
    pub next: Option<Id>,
}

#[derive(Clone, Debug)]
pub struct Dom {
    pub nodes: Vec<Node>,
}

impl Dom {
    pub const ROOT: Id = 0;

    fn new() -> Dom {
        Dom { nodes: vec![Node { data: Data::Root, parent: None, first: None, last: None, prev: None, next: None }] }
    }

    /// The body of `html` parsed as a document, under a root of its own.
    /// Comments, doctypes and processing instructions are left out (the
    /// sanitizer and Turndown drop them anyway).
    pub fn parse_body(html: &str) -> Dom {
        let opts = html5ever::ParseOpts {
            tree_builder: html5ever::tree_builder::TreeBuilderOpts { scripting_enabled: false, ..Default::default() },
            ..Default::default()
        };
        let rc = html5ever::parse_document(RcDom::default(), opts).one(html);
        let mut dom = Dom::new();
        if let Some(body) = find_body(&rc.document) {
            dom.copy_children(&body, Dom::ROOT);
        }
        dom
    }

    fn copy_children(&mut self, from: &Handle, to: Id) {
        for child in from.children.borrow().iter() {
            match &child.data {
                NodeData::Element { name, attrs, .. } => {
                    let attrs = attrs.borrow().iter().map(|a| (attr_name(a), a.value.to_string())).collect();
                    let id = self.create(Data::Element { name: name.local.to_string().to_ascii_lowercase(), attrs });
                    self.append(to, id);
                    // `<template>` holds its content apart (`template_contents`): it has no children.
                    self.copy_children(child, id);
                }
                NodeData::Text { contents } => {
                    let text = contents.borrow().to_string();
                    // Adjacent text joins, as it does when serialized and parsed again.
                    match self.nodes[to].last.map(|last| &mut self.nodes[last].data) {
                        Some(Data::Text(previous)) => previous.push_str(&text),
                        _ => {
                            let id = self.create(Data::Text(text));
                            self.append(to, id);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    pub fn create(&mut self, data: Data) -> Id {
        self.nodes.push(Node { data, parent: None, first: None, last: None, prev: None, next: None });
        self.nodes.len() - 1
    }

    pub fn append(&mut self, parent: Id, child: Id) {
        let last = self.nodes[parent].last;
        self.nodes[child].parent = Some(parent);
        self.nodes[child].prev = last;
        self.nodes[child].next = None;
        match last {
            Some(last) => self.nodes[last].next = Some(child),
            None => self.nodes[parent].first = Some(child),
        }
        self.nodes[parent].last = Some(child);
    }

    /// Takes `id` out of its parent; returns its next sibling.
    pub fn detach(&mut self, id: Id) -> Option<Id> {
        let (parent, prev, next) = (self.nodes[id].parent, self.nodes[id].prev, self.nodes[id].next);
        match prev {
            Some(prev) => self.nodes[prev].next = next,
            None => {
                if let Some(parent) = parent {
                    self.nodes[parent].first = next;
                }
            }
        }
        match next {
            Some(next) => self.nodes[next].prev = prev,
            None => {
                if let Some(parent) = parent {
                    self.nodes[parent].last = prev;
                }
            }
        }
        self.nodes[id].parent = None;
        self.nodes[id].prev = None;
        self.nodes[id].next = None;
        next
    }

    /// Puts `id`'s children where it is, and takes it out. Text that ends up
    /// beside text joins it, as reparsing serialized HTML would join it.
    pub fn unwrap(&mut self, id: Id) {
        let moved = self.children(id);
        for c in &moved {
            self.detach(*c);
            self.insert_before(id, *c);
        }
        let next = self.detach(id);
        // Join text across the seams on either side.
        if let Some(first) = moved.first() {
            self.join_with_previous(*first);
        }
        if let Some(next) = next {
            self.join_with_previous(next);
        }
    }

    /// Takes `id` and its subtree out; adjacent text on either side joins.
    pub fn remove(&mut self, id: Id) {
        let next = self.detach(id);
        if let Some(next) = next {
            self.join_with_previous(next);
        }
    }

    /// Merges text node `id` into a text node just before it.
    fn join_with_previous(&mut self, id: Id) {
        let Some(prev) = self.nodes[id].prev else { return };
        let (Data::Text(_), Data::Text(text)) = (&self.nodes[prev].data, &self.nodes[id].data) else { return };
        let text = text.clone();
        if let Data::Text(previous) = &mut self.nodes[prev].data {
            previous.push_str(&text);
        }
        self.detach(id);
    }

    pub fn insert_before(&mut self, reference: Id, id: Id) {
        let parent = self.nodes[reference].parent;
        let prev = self.nodes[reference].prev;
        self.nodes[id].parent = parent;
        self.nodes[id].prev = prev;
        self.nodes[id].next = Some(reference);
        self.nodes[reference].prev = Some(id);
        match prev {
            Some(prev) => self.nodes[prev].next = Some(id),
            None => {
                if let Some(parent) = parent {
                    self.nodes[parent].first = Some(id);
                }
            }
        }
    }

    pub fn children(&self, id: Id) -> Vec<Id> {
        let mut out = Vec::new();
        let mut child = self.nodes[id].first;
        while let Some(c) = child {
            out.push(c);
            child = self.nodes[c].next;
        }
        out
    }

    /// The element's lower-case name, or `None` for text and the root.
    pub fn name(&self, id: Id) -> Option<&str> {
        match &self.nodes[id].data {
            Data::Element { name, .. } => Some(name),
            _ => None,
        }
    }

    pub fn is(&self, id: Id, name: &str) -> bool {
        self.name(id) == Some(name)
    }

    pub fn is_text(&self, id: Id) -> bool {
        matches!(self.nodes[id].data, Data::Text(_))
    }

    pub fn attr(&self, id: Id, name: &str) -> Option<&str> {
        match &self.nodes[id].data {
            Data::Element { attrs, .. } => attrs.iter().find(|(key, _)| key == name).map(|(_, v)| v.as_str()),
            _ => None,
        }
    }

    /// `textContent`.
    pub fn text_content(&self, id: Id) -> String {
        let mut out = String::new();
        self.collect_text(id, &mut out);
        out
    }

    fn collect_text(&self, id: Id, out: &mut String) {
        match &self.nodes[id].data {
            Data::Text(text) => out.push_str(text),
            _ => {
                let mut child = self.nodes[id].first;
                while let Some(c) = child {
                    self.collect_text(c, out);
                    child = self.nodes[c].next;
                }
            }
        }
    }

    /// Whether `id` has a descendant element named one of `names`.
    pub fn has_descendant(&self, id: Id, names: &[&str]) -> bool {
        let mut child = self.nodes[id].first;
        while let Some(c) = child {
            if self.name(c).is_some_and(|n| names.contains(&n)) || self.has_descendant(c, names) {
                return true;
            }
            child = self.nodes[c].next;
        }
        false
    }

    /// The first descendant element named `name` (`querySelector`).
    pub fn find(&self, id: Id, name: &str) -> Option<Id> {
        let mut child = self.nodes[id].first;
        while let Some(c) = child {
            if self.is(c, name) {
                return Some(c);
            }
            if let Some(found) = self.find(c, name) {
                return Some(found);
            }
            child = self.nodes[c].next;
        }
        None
    }

    /// The parent's element children (`parentNode.children`).
    pub fn element_children(&self, id: Id) -> Vec<Id> {
        self.children(id).into_iter().filter(|c| self.name(*c).is_some()).collect()
    }
}

fn attr_name(attribute: &html5ever::Attribute) -> String {
    let local = attribute.name.local.to_string();
    match &attribute.name.prefix {
        Some(prefix) => format!("{prefix}:{local}"),
        None => local,
    }
}

fn find_body(handle: &Handle) -> Option<Handle> {
    for child in handle.children.borrow().iter() {
        if let NodeData::Element { name, .. } = &child.data {
            if &*name.local == "body" {
                return Some(child.clone());
            }
            if let Some(found) = find_body(child) {
                return Some(found);
            }
        }
    }
    None
}
