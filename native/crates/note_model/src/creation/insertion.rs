//! `src/creation/template-insertion.ts`: Insert template's property merge.
//! The note keeps its scalar values; template list values it lacks are
//! added, and template keys it lacks are added.
//!
//! The TypeScript re-serializes the merged header with the `yaml` package
//! (`Document.toString`). Here the note's pairs keep their source text and
//! only a merged list is written again, in `yaml`'s style (`[ a, b ]`, or a
//! block list indented two spaces); pairs from the template keep the
//! template's text. Comments survive, which `toString` would also keep.

use crate::frontmatter::{Frontmatter, inspect_frontmatter};
use crate::yaml::{Kind, Node, Value, parse_document};

/// `templateInsertion`'s result: the body to insert at the selection, the
/// merged header (`---\n…---\n`) when the template has properties, and
/// where the body starts in the rendered template (to map its cursor).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Insertion {
    pub body: String,
    pub header: Option<String>,
    pub template_offset: usize,
}

fn key_text(node: &Node) -> Option<&str> {
    match &node.kind {
        Kind::Scalar { value: Value::Str(text), .. } => Some(text),
        _ => None,
    }
}

fn scalar_eq(a: &Node, b: &Node) -> bool {
    match (&a.kind, &b.kind) {
        (Kind::Scalar { value: x, .. }, Kind::Scalar { value: y, .. }) => match (x, y) {
            (Value::Str(x), Value::Str(y)) => x == y,
            (Value::Bool(x), Value::Bool(y)) => x == y,
            (Value::Num(x), Value::Num(y)) => x == y,
            (Value::Null, Value::Null) => true,
            _ => false,
        },
        _ => false,
    }
}

/// A pair's source text: from its key to the end of its value.
fn pair_text(src: &str, key: &Node, value: Option<&Node>) -> String {
    let end = match value {
        Some(value) => value.range[1],
        None => src[key.range[1]..].find('\n').map_or(src.len(), |at| key.range[1] + at),
    };
    src[key.range[0]..end.max(key.range[0])].trim_end_matches(['\n', '\r']).to_owned()
}

/// `templateInsertion(note, template)`.
pub fn template_insertion(note: &str, template: &str) -> Result<Insertion, String> {
    let incoming = inspect_frontmatter(template);
    let current = inspect_frontmatter(note);
    let (yaml_start, yaml_end, body_start) = match &incoming {
        Frontmatter::Invalid { .. } => return Err("Fix the template’s YAML before inserting it.".into()),
        Frontmatter::None => return Ok(Insertion { body: template.to_owned(), header: None, template_offset: 0 }),
        Frontmatter::Valid { yaml_start, yaml_end, body_start, .. } => (*yaml_start, *yaml_end, *body_start),
    };
    if matches!(current, Frontmatter::Invalid { .. }) {
        return Err("Fix this note’s YAML before merging template properties.".into());
    }
    let body = template[body_start..].to_owned();
    let source_text = &template[yaml_start..yaml_end];
    let source = parse_document(source_text);
    let Some(Node { kind: Kind::Map { items: incoming_items, .. }, .. }) = &source.contents else {
        return Ok(Insertion { body, header: None, template_offset: body_start });
    };
    let target_text = match &current {
        Frontmatter::Valid { yaml_start, yaml_end, .. } => &note[*yaml_start..*yaml_end],
        _ => "",
    };
    let target = parse_document(if target_text.trim().is_empty() { "{}" } else { target_text });
    let target_items = match &target.contents {
        Some(Node { kind: Kind::Map { items, .. }, .. }) => items.clone(),
        _ => Vec::new(),
    };
    // The note's pairs, each possibly gaining list items.
    let mut lines: Vec<String> = Vec::new();
    let mut gained: Vec<Vec<&Node>> = vec![Vec::new(); target_items.len()];
    let mut added: Vec<String> = Vec::new();
    for pair in incoming_items {
        let key = key_text(&pair.key).ok_or_else(|| "Template property names must be text.".to_owned())?;
        match target_items.iter().position(|existing| key_text(&existing.key) == Some(key)) {
            None => added.push(pair_text(source_text, &pair.key, pair.value.as_ref())),
            Some(index) => {
                if let (Some(Node { kind: Kind::Seq { items: old }, .. }), Some(Node { kind: Kind::Seq { items: new }, .. })) =
                    (&target_items[index].value, &pair.value)
                {
                    for value in new {
                        let scalar = matches!(value.kind, Kind::Scalar { .. });
                        let present = old.iter().chain(gained[index].iter().copied()).any(|item| scalar_eq(item, value));
                        if scalar && !present {
                            gained[index].push(value);
                        }
                    }
                }
            }
        }
    }
    for (index, pair) in target_items.iter().enumerate() {
        if gained[index].is_empty() {
            lines.push(pair_text(target_text, &pair.key, pair.value.as_ref()));
            continue;
        }
        let Some(Node { kind: Kind::Seq { items: old }, range, .. }) = &pair.value else { continue };
        let raw = |src: &str, node: &Node| src[node.range[0]..node.range[1]].to_owned();
        let mut values: Vec<String> = old.iter().map(|item| raw(target_text, item)).collect();
        values.extend(gained[index].iter().map(|item| raw(source_text, item)));
        let key = &target_text[pair.key.range[0]..pair.key.range[1]];
        let flow = target_text[range[0]..].starts_with('[');
        lines.push(if flow {
            format!("{key}: [ {} ]", values.join(", "))
        } else {
            format!("{key}:\n{}", values.iter().map(|value| format!("  - {value}")).collect::<Vec<_>>().join("\n"))
        });
    }
    lines.extend(added);
    let yaml: String = lines.iter().map(|line| format!("{line}\n")).collect();
    Ok(Insertion { body, header: Some(format!("---\n{yaml}---\n")), template_offset: body_start })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_existing_scalar_values_and_merges_lists_without_changing_the_note_body() {
        let result = template_insertion(
            "---\ntype: note\ntags: [old]\n---\nExisting body",
            "---\ntype: meeting\ntags: [old, new]\nstatus: open\n---\nInserted body",
        )
        .unwrap();
        let header = result.header.unwrap();
        assert!(header.contains("type: note"), "{header}");
        assert!(header.contains("status: open"), "{header}");
        assert!(header.contains("[ old, new ]"), "{header}");
        assert_eq!(result.body, "Inserted body");
        assert!(inspect_frontmatter(&format!("{header}Existing body")).is_valid());
    }

    #[test]
    fn plain_templates_and_errors() {
        assert_eq!(template_insertion("Body", "Plain").unwrap(), Insertion { body: "Plain".into(), header: None, template_offset: 0 });
        assert!(template_insertion("Body", "---\na: [\n---\nx").unwrap_err().contains("template’s YAML"));
        assert!(template_insertion("---\na: [\n---\nx", "---\nb: 1\n---\ny").unwrap_err().contains("this note’s YAML"));
        // A note without a header gets the template's properties.
        let result = template_insertion("Body", "---\ntags:\n  - meeting\n---\nAttendees: ").unwrap();
        assert_eq!(result.header.as_deref(), Some("---\ntags:\n  - meeting\n---\n"));
        assert_eq!(result.template_offset, "---\ntags:\n  - meeting\n---\n".len());
        // A block list gains items as a block list.
        let result = template_insertion("---\ntags:\n  - a\n---\n", "---\ntags:\n  - b\n---\n").unwrap();
        assert_eq!(result.header.as_deref(), Some("---\ntags:\n  - a\n  - b\n---\n"));
    }
}
