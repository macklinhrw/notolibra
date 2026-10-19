//! A feed's XML as the tree fast-xml-parser gives `src/feeds/parse.ts`
//! (`ignoreAttributes: false`, `trimValues: true`, `htmlEntities: true`,
//! no number parsing): elements keep their prefixed names (`dc:creator`),
//! text pieces are trimmed, then their entities decoded; CDATA is kept as
//! written. An element's text is its own pieces joined, or, with none, the
//! words of its children (the first of each name), as `text()` reads it.

use quick_xml::events::Event;

#[derive(Debug, Default, Clone)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Element>,
    /// The element's own text pieces (trimmed, decoded; CDATA raw).
    pub pieces: Vec<String>,
}

impl Element {
    /// `attr(node, name)`.
    pub fn attr(&self, name: &str) -> &str {
        self.attrs.iter().find(|(key, _)| key == name).map_or("", |(_, value)| value.as_str())
    }

    pub fn has_attr(&self, name: &str) -> bool {
        self.attrs.iter().any(|(key, _)| key == name)
    }

    /// The first child named `name`.
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|child| child.name == name)
    }

    /// Every child named `name` (`list(node[name])`).
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |child| child.name == name)
    }

    /// `text(node)`.
    pub fn text(&self) -> String {
        if !self.pieces.is_empty() {
            return self.pieces.concat();
        }
        let mut seen: Vec<&str> = Vec::new();
        let mut words = Vec::new();
        for child in &self.children {
            if seen.contains(&child.name.as_str()) {
                continue;
            }
            seen.push(&child.name);
            words.push(child.text());
        }
        words.join(" ")
    }

    /// `text(node[name])`: the first such child's text, or nothing.
    pub fn text_of(&self, name: &str) -> String {
        self.child(name).map(Element::text).unwrap_or_default()
    }
}

/// The entities fast-xml-parser decodes: XML's five, numeric references and
/// its `htmlEntities` table. Others stay as written.
fn entity(name: &str) -> Option<String> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse::<u32>().ok()?,
        };
        return char::from_u32(code).map(String::from);
    }
    let text = match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{a0}",
        "cent" => "¢",
        "pound" => "£",
        "yen" => "¥",
        "euro" => "€",
        "copy" => "©",
        "reg" => "®",
        "inr" => "₹",
        _ => return None,
    };
    Some(text.to_owned())
}

/// Decodes the entity references in raw XML text.
pub fn decode(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_owned();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        match after.find(';').filter(|end| *end > 0 && *end <= 32) {
            Some(end) if entity(&after[..end]).is_some() => {
                out.push_str(&entity(&after[..end]).unwrap());
                rest = &after[end + 1..];
            }
            _ => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The document's top-level elements, or why it can't be read.
pub fn parse(text: &str) -> Result<Vec<Element>, String> {
    let mut reader = quick_xml::Reader::from_str(text);
    let config = reader.config_mut();
    config.trim_text(false);
    config.check_end_names = true;
    config.expand_empty_elements = false;
    let mut stack: Vec<Element> = vec![Element::default()];
    // The text since the last tag: trimmed, then decoded, as one piece.
    let mut segment = String::new();
    fn flush(segment: &mut String, stack: &mut [Element]) {
        let trimmed = segment.trim();
        if !trimmed.is_empty() {
            let decoded = decode(trimmed);
            stack.last_mut().unwrap().pieces.push(decoded);
        }
        segment.clear();
    }
    fn open(start: &quick_xml::events::BytesStart<'_>) -> Element {
        let name = String::from_utf8_lossy(start.name().as_ref()).into_owned();
        let mut attrs = Vec::new();
        for attribute in start.attributes().with_checks(false).flatten() {
            let key = String::from_utf8_lossy(attribute.key.as_ref()).into_owned();
            let value = decode(&String::from_utf8_lossy(&attribute.value));
            if !attrs.iter().any(|(k, _): &(String, String)| *k == key) {
                attrs.push((key, value));
            }
        }
        Element { name, attrs, ..Default::default() }
    }
    loop {
        match reader.read_event() {
            Ok(Event::Start(start)) => {
                flush(&mut segment, &mut stack);
                stack.push(open(&start));
            }
            Ok(Event::Empty(start)) => {
                flush(&mut segment, &mut stack);
                let element = open(&start);
                stack.last_mut().unwrap().children.push(element);
            }
            Ok(Event::End(_)) => {
                flush(&mut segment, &mut stack);
                if stack.len() > 1 {
                    let done = stack.pop().unwrap();
                    stack.last_mut().unwrap().children.push(done);
                }
            }
            Ok(Event::Text(text)) => segment.push_str(&String::from_utf8_lossy(&text.into_inner())),
            Ok(Event::GeneralRef(reference)) => {
                segment.push('&');
                segment.push_str(&String::from_utf8_lossy(&reference.into_inner()));
                segment.push(';');
            }
            Ok(Event::CData(data)) => {
                flush(&mut segment, &mut stack);
                let raw = String::from_utf8_lossy(&data.into_inner()).into_owned();
                if !raw.is_empty() {
                    stack.last_mut().unwrap().pieces.push(raw);
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    flush(&mut segment, &mut stack);
    // A document cut short keeps what it opened.
    while stack.len() > 1 {
        let done = stack.pop().unwrap();
        stack.last_mut().unwrap().children.push(done);
    }
    Ok(stack.pop().unwrap().children)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_text_as_fast_xml_parser_does() {
        let roots = parse("<?xml version=\"1.0\"?><a x=\"1 &amp; 2\"> <b> Hi &amp;amp; there </b><c><![CDATA[ <p>raw</p> ]]></c><d><e>one</e><e>two</e><f>three</f></d></a>").unwrap();
        let a = &roots[0];
        assert_eq!(a.attr("x"), "1 & 2");
        assert_eq!(a.text_of("b"), "Hi &amp; there");
        assert_eq!(a.text_of("c"), " <p>raw</p> ");
        assert_eq!(a.text_of("d"), "one three");
        assert!(parse("<a><b></a>").is_err());
        assert_eq!(parse("<a><b>cut").unwrap()[0].text_of("b"), "cut");
        assert_eq!(decode("&nbsp;&hellip;&#8217;&#x41;"), "\u{a0}&hellip;’A");
    }
}
