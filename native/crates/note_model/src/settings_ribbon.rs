//! The `ribbon` key ([`crate::ribbon`]): a list of `{ id, visible }`, read
//! as `electron/settings-schema.ts` validates it (but keeping ids this app
//! doesn't know, see `crate::ribbon`) and written as the Electron app's
//! `yaml` package writes it: a block list of block maps in block
//! frontmatter, or a flow list of flow maps inside a flow map (the Electron
//! app writes a file it created from nothing as one `{ … }` map). A child
//! module of `settings`, so it reads the frontmatter's nodes as the other
//! keys do.

use super::{DEFAULT_BODY, Kind, Node, Value, document_parts, read_settings, scalar, top_map, yaml_string};
use crate::ribbon::RibbonEntry;

const MESSAGE: &str = "ribbon must be a list of items, each with an id and visible (true or false).";

/// `ribbon`'s value.
pub(super) fn read(node: Option<&Node>) -> Result<Vec<RibbonEntry>, String> {
    let Some(Node { kind: Kind::Seq { items }, .. }) = node else { return Err(MESSAGE.into()) };
    items
        .iter()
        .map(|item| {
            let Kind::Map { items: fields, .. } = &item.kind else { return Err(MESSAGE.to_owned()) };
            let field = |key: &str| {
                fields
                    .iter()
                    .find(|pair| matches!(scalar(Some(&pair.key)), Some(Value::Str(name)) if name == key))
                    .and_then(|pair| pair.value.as_ref())
            };
            match (scalar(field("id")), scalar(field("visible"))) {
                (Some(Value::Str(id)), Some(Value::Bool(visible))) if !id.is_empty() => {
                    Ok(RibbonEntry { id: id.clone(), visible: *visible })
                }
                _ => Err(MESSAGE.to_owned()),
            }
        })
        .collect()
}

/// An id as a flow scalar: plain when that reads back the same and holds no
/// flow indicator, else double-quoted.
fn flow_string(value: &str) -> String {
    let written = yaml_string(value);
    if written.starts_with('"') || !value.contains([',', '[', ']', '{', '}']) { written } else { crate::frontmatter::json_string(value) }
}

/// The settings text with `ribbon` set to `layout` (its order and every id
/// kept): the existing value replaced, or the key added at the end of the
/// frontmatter. Refused when ids repeat (`Ribbon items must be unique.`)
/// or the result doesn't read back as `layout`.
pub fn set_ribbon(text: &str, layout: &[RibbonEntry]) -> Result<String, String> {
    let mut ids = std::collections::HashSet::new();
    if !layout.iter().all(|entry| ids.insert(entry.id.as_str())) {
        return Err("Ribbon items must be unique.".into());
    }
    read_settings(text)?;
    let parts = document_parts(text)?;
    let map = top_map(text, parts.as_ref())?;
    let out = match (&parts, map.as_ref().map(|map| &map.kind)) {
        (Some(parts), Some(Kind::Map { flow: true, items })) if !text[parts.yaml.clone()].trim().is_empty() => {
            let yaml = parts.yaml.start;
            let column = |at: usize| at - text[..at].rfind('\n').map_or(0, |n| n + 1);
            let flow = |indent: usize| {
                let pad = " ".repeat(indent);
                let rows: Vec<String> = layout
                    .iter()
                    .map(|entry| format!("{pad}    {{ id: {}, visible: {} }}", flow_string(&entry.id), entry.visible))
                    .collect();
                if rows.is_empty() { "[]".to_owned() } else { format!("[\n{}\n{pad}  ]", rows.join(",\n")) }
            };
            let existing = items.iter().find(|pair| matches!(scalar(Some(&pair.key)), Some(Value::Str(name)) if name == "ribbon"));
            match existing {
                Some(pair) => {
                    let indent = column(yaml + pair.key.range[0]);
                    match &pair.value {
                        Some(value) => format!("{}{}{}", &text[..yaml + value.range[0]], flow(indent), &text[yaml + value.range[1]..]),
                        None => {
                            let colon = yaml + pair.key.range[1] + text[yaml + pair.key.range[1]..].find(':').map_or(0, |at| at + 1);
                            format!("{} {}{}", &text[..colon], flow(indent), &text[colon..])
                        }
                    }
                }
                None => {
                    let map = map.as_ref().expect("a map");
                    match items.last() {
                        Some(last) => {
                            let indent = column(yaml + last.key.range[0]);
                            let end = yaml + last.value.as_ref().map_or(last.key.range[1], |value| value.range[1]);
                            format!(
                                "{},\n{}ribbon:\n{}  {}{}",
                                &text[..end],
                                " ".repeat(indent),
                                " ".repeat(indent),
                                flow(indent),
                                &text[end..]
                            )
                        }
                        // `{}`: the item goes inside the braces.
                        None => {
                            let close = yaml + map.range[1].saturating_sub(1);
                            format!("{}\n  ribbon:\n    {}\n{}", &text[..close], flow(2), &text[close..])
                        }
                    }
                }
            }
        }
        _ => {
            let mut block = String::from("ribbon:\n");
            for entry in layout {
                block.push_str(&format!("  - id: {}\n    visible: {}\n", yaml_string(&entry.id), entry.visible));
            }
            if layout.is_empty() {
                block = "ribbon: []\n".into();
            }
            match parts {
                None => format!("---\n{block}---\n{}", if text.is_empty() { DEFAULT_BODY } else { text }),
                Some(parts) => {
                    let yaml = &text[parts.yaml.clone()];
                    let eol = if text[..parts.yaml.start].ends_with("\r\n") { "\r\n" } else { "\n" };
                    let block = block.replace('\n', eol);
                    let lines: Vec<&str> = yaml.split_inclusive('\n').collect();
                    let yaml = match lines.iter().position(|line| line.starts_with("ribbon:")) {
                        Some(start) => {
                            let mut end = start + 1;
                            while end < lines.len() && (lines[end].starts_with([' ', '\t', '-']) || lines[end].trim().is_empty()) {
                                end += 1;
                            }
                            let block = if end == lines.len() { block.trim_end_matches(['\n', '\r']) } else { block.as_str() };
                            format!("{}{block}{}", lines[..start].concat(), lines[end..].concat())
                        }
                        None if yaml.is_empty() => block.trim_end_matches(['\n', '\r']).to_owned(),
                        None => format!("{yaml}{eol}{}", block.trim_end_matches(['\n', '\r'])),
                    };
                    let body = &text[parts.body..];
                    format!(
                        "{}{yaml}{}{}",
                        &text[..parts.yaml.start],
                        &text[parts.yaml.end..parts.body],
                        if body.is_empty() { DEFAULT_BODY } else { body }
                    )
                }
            }
        }
    };
    let read = read_settings(&out)?;
    if read.ribbon.as_deref() != Some(layout) {
        return Err("The ribbon couldn’t be written. Edit .second-brain/settings.md by hand.".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::ribbon::{RibbonEntry, complete, default_ribbon, move_item};

    fn entries(items: &[(&str, bool)]) -> Vec<RibbonEntry> {
        items.iter().map(|(id, visible)| RibbonEntry::new(id, *visible)).collect()
    }

    #[test]
    fn a_missing_key_takes_the_native_default() {
        let settings = read_settings("---\ntheme: gruvbox\n---\n").unwrap();
        assert_eq!(settings.ribbon, None);
        assert_eq!(settings.ribbon_layout(), default_ribbon());
    }

    #[test]
    fn reads_the_layout_and_keeps_unknown_ids() {
        let text = "---\nribbon:\n  - id: search\n    visible: true\n  - id: future-thing\n    visible: false\n  - id: settings\n    visible: false\n---\n";
        let settings = read_settings(text).unwrap();
        assert_eq!(settings.ribbon, Some(entries(&[("search", true), ("future-thing", false), ("settings", false)])));
        let layout = settings.ribbon_layout();
        assert_eq!(layout.len(), 34);
        assert_eq!(layout[1].id, "future-thing");
        for bad in [
            "ribbon: search",
            "ribbon:\n  - id: search",
            "ribbon:\n  - id: 3\n    visible: true",
            "ribbon:\n  - visible: true",
            "ribbon:\n  - id: search\n    visible: yes",
        ] {
            let text = format!("---\n{bad}\nfontSize: 18\n---\n");
            assert!(super::read(None).unwrap_err().contains("ribbon must be a list"));
            // Read as missing, without refusing the rest of the file; a save replaces it.
            let settings = read_settings(&text).unwrap();
            assert_eq!((settings.ribbon.as_deref(), settings.font_size), (None, 18.), "{bad}");
            let fixed = set_ribbon(&text, &default_ribbon()).unwrap();
            assert_eq!(read_settings(&fixed).unwrap().ribbon.unwrap(), default_ribbon(), "{fixed}");
        }
    }

    #[test]
    fn writes_block_lists_and_round_trips() {
        let text = "---\ntheme: gruvbox\nribbon:\n  - id: search\n    visible: true\nfontSize: 18\n---\nBody\n";
        let layout = move_item(&complete(&read_settings(text).unwrap().ribbon.unwrap()), "settings", Some("search"));
        let out = set_ribbon(text, &layout).unwrap();
        assert!(
            out.starts_with(
                "---\ntheme: gruvbox\nribbon:\n  - id: settings\n    visible: true\n  - id: search\n    visible: true\n  - id: new-note\n"
            ),
            "{out}"
        );
        // The launcher, Audio and Tutor mode, completed last, are shown.
        assert!(out.ends_with("  - id: launcher\n    visible: true\n  - id: audio\n    visible: true\n  - id: tutor-mode\n    visible: true\nfontSize: 18\n---\nBody\n"), "{out}");
        assert_eq!(read_settings(&out).unwrap().ribbon.unwrap(), layout);
        assert_eq!(read_settings(&out).unwrap().font_size, 18.);
        // Added when missing; a file with nothing gets the default body.
        let out = set_ribbon("---\ntheme: gruvbox\n---\nBody\n", &entries(&[("search", false)])).unwrap();
        assert_eq!(out, "---\ntheme: gruvbox\nribbon:\n  - id: search\n    visible: false\n---\nBody\n");
        let out = set_ribbon("", &entries(&[("search", false)])).unwrap();
        assert_eq!(out, format!("---\nribbon:\n  - id: search\n    visible: false\n---\n{DEFAULT_BODY}"));
        // Unknown ids and their order survive.
        let odd = entries(&[("future-thing", true), ("search", false)]);
        assert_eq!(read_settings(&set_ribbon(text, &odd).unwrap()).unwrap().ribbon.unwrap(), odd);
        assert_eq!(set_ribbon(text, &entries(&[("search", true), ("search", false)])).unwrap_err(), "Ribbon items must be unique.");
        // Unreadable settings are refused rather than rewritten.
        assert!(set_ribbon("---\nfontSize: [\n---\n", &odd).is_err());
    }

    // The Electron app writes a vault's settings it created from nothing as
    // one flow map (Macklin's vault, October 18, 2026).
    #[test]
    fn writes_inside_a_flow_map() {
        let text = "---\n{\n  fontSize: 19,\n  ribbon:\n    [\n      { id: new-note, visible: true },\n      { id: search, visible: false }\n    ],\n  theme: tokyo-night\n}\n---\n\n# Workspace settings\n";
        let read = read_settings(text).unwrap();
        assert_eq!(read.ribbon, Some(entries(&[("new-note", true), ("search", false)])));
        let layout = entries(&[("search", true), ("new-note", true), ("future-thing", false)]);
        let out = set_ribbon(text, &layout).unwrap();
        assert_eq!(
            out,
            "---\n{\n  fontSize: 19,\n  ribbon:\n    [\n      { id: search, visible: true },\n      { id: new-note, visible: true },\n      { id: future-thing, visible: false }\n    ],\n  theme: tokyo-night\n}\n---\n\n# Workspace settings\n"
        );
        let again = read_settings(&out).unwrap();
        assert_eq!((again.ribbon.unwrap(), again.font_size, again.theme), (layout.clone(), 19., crate::palette::ThemeId::TokyoNight));
        // Without the key: added after the last item.
        let bare = "---\n{\n  fontSize: 19,\n  theme: tokyo-night\n}\n---\nBody\n";
        let out = set_ribbon(bare, &layout).unwrap();
        assert!(
            out.starts_with("---\n{\n  fontSize: 19,\n  theme: tokyo-night,\n  ribbon:\n    [\n      { id: search, visible: true },"),
            "{out}"
        );
        assert_eq!(read_settings(&out).unwrap().ribbon.unwrap(), layout);
        // The whole default round-trips in either style.
        for start in [text, bare, "---\ntheme: gruvbox\n---\n", ""] {
            let out = set_ribbon(start, &default_ribbon()).unwrap();
            assert_eq!(read_settings(&out).unwrap().ribbon.unwrap(), default_ribbon(), "{out}");
            assert_eq!(set_ribbon(&out, &default_ribbon()).unwrap(), out);
        }
    }
}
