//! Notolibra patch: synthesized small caps, as Chromium draws them.
//!
//! `font-variant-caps: small-caps` maps to the OpenType `smcp` feature,
//! which most fonts don't have (none of the macOS reading fonts do). Blink
//! then synthesizes them (`SmallCapsIterator`): letters with an uppercase
//! form are set in uppercase at 0.7 of the size; the rest are unchanged.
//! This does the same for text whose first available font lacks `smcp`.

use blitz_traits::node_id::NodeId;
use parley::FontContext;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use style::properties::ComputedValues;

/// Blink's `kSmallCapsFontSizeMultiplier`.
pub(crate) const SIZE: f32 = 0.7;

thread_local! {
    /// Text nodes of the context being built whose small caps are
    /// synthesized.
    static NODES: RefCell<HashSet<NodeId>> = RefCell::new(HashSet::new());
    /// Whether a face (file, index) has `smcp`.
    static FEATURE: RefCell<HashMap<(u64, u32), bool>> = RefCell::new(HashMap::new());
}

fn wants_small_caps(style: &ComputedValues) -> bool {
    style.clone_font_variant_caps() == style::computed_values::font_variant_caps::T::SmallCaps
}

/// Whether the first available font of a style's font stack has `smcp`.
fn has_feature(style: &ComputedValues, font_ctx: &mut FontContext) -> bool {
    let font = style.get_font();
    let weight = parley::FontWeight::new(font.font_weight.value());
    let italic = font.font_style != style::values::computed::font::FontStyle::NORMAL;
    for family in font.font_family.families.list.iter() {
        let name = match family {
            style::values::computed::font::SingleFontFamily::FamilyName(name) => name.name.as_str().to_owned(),
            style::values::computed::font::SingleFontFamily::Generic(generic) => match generic {
                style::values::computed::font::GenericFontFamily::Serif => "Times".into(),
                style::values::computed::font::GenericFontFamily::SansSerif => "Helvetica".into(),
                style::values::computed::font::GenericFontFamily::Monospace => "Courier".into(),
                _ => continue,
            },
        };
        let Some(info) = font_ctx.collection.family_by_name(&name) else { continue };
        let style_query = if italic { parley::FontStyle::Italic } else { parley::FontStyle::Normal };
        let Some(face) = info.match_font(parley::FontWidth::NORMAL, style_query, weight, true) else { continue };
        let Some(blob) = face.load(Some(&mut font_ctx.source_cache)) else { continue };
        let key = (blob.id(), face.index());
        if let Some(known) = FEATURE.with(|f| f.borrow().get(&key).copied()) {
            return known;
        }
        let found = gsub_has_smcp(blob.data(), face.index());
        FEATURE.with(|f| f.borrow_mut().insert(key, found));
        return found;
    }
    false
}

fn gsub_has_smcp(data: &[u8], index: u32) -> bool {
    use skrifa::raw::TableProvider as _;
    let Ok(font) = skrifa::FontRef::from_index(data, index) else { return false };
    let Ok(gsub) = font.gsub() else { return false };
    let Ok(features) = gsub.feature_list() else { return false };
    features.feature_records().iter().any(|record| record.feature_tag() == skrifa::raw::types::Tag::new(b"smcp"))
}

/// Marks the inline formatting context's text that needs synthesized
/// small caps (before its builder takes the font context).
pub(crate) fn prepare(nodes: &crate::NodeTree, root: NodeId, font_ctx: &mut FontContext) {
    NODES.with(|set| set.borrow_mut().clear());
    let mut stack: Vec<NodeId> = nodes[root].children.iter().rev().copied().collect();
    let mut decided: HashMap<NodeId, bool> = HashMap::new();
    while let Some(id) = stack.pop() {
        let node = &nodes[id];
        match &node.data {
            crate::NodeData::Text(_) => {
                let Some(parent) = node.parent else { continue };
                let synthesize = match decided.get(&parent) {
                    Some(&known) => known,
                    None => {
                        let known = nodes[parent].primary_styles().is_some_and(|style| wants_small_caps(&style) && !has_feature(&style, font_ctx));
                        decided.insert(parent, known);
                        known
                    }
                };
                if synthesize {
                    NODES.with(|set| set.borrow_mut().insert(id));
                }
            }
            crate::NodeData::Element(_) | crate::NodeData::AnonymousBlock(_) => {
                // Inline content only; atomic boxes lay out their own text.
                if node.flags.is_inline_root() && id != root {
                    continue;
                }
                stack.extend(node.children.iter().rev().copied());
            }
            _ => {}
        }
    }
}

pub(crate) fn synthesize(node: NodeId) -> bool {
    NODES.with(|set| set.borrow().contains(&node))
}

pub(crate) fn end() {
    NODES.with(|set| set.borrow_mut().clear());
}

/// Splits text into runs: `(text, small)`, where small runs are the
/// letters with an uppercase form, already uppercased.
pub(crate) fn runs(text: &str) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for c in text.chars() {
        let upper: String = c.to_uppercase().collect();
        let small = upper.chars().ne(std::iter::once(c));
        match out.last_mut() {
            Some((run, kind)) if *kind == small => {
                if small {
                    run.push_str(&upper);
                } else {
                    run.push(c);
                }
            }
            _ => out.push((if small { upper } else { c.to_string() }, small)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn lowercase_letters_become_small_capitals() {
        assert_eq!(super::runs("Ab 1c"), vec![("A".into(), false), ("B".into(), true), (" 1".into(), false), ("C".into(), true)]);
    }
}
