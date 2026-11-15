//! Tables, callouts and formulas in messages, as the note editor's Reading
//! view draws them (`editor::blocks`, `editor::math`; docs/native-chat.md,
//! D8 "One Markdown"). The specs are built from a parse of the part of the
//! message being reparsed, at its offset; formulas need the window to lay
//! out, so they are noted per line here and typeset when the line is laid
//! out (`Formula::apply`).

use crate::editor::blocks::{BlockKind, BlockSpec, CalloutSpec, TableSpec, callout_look};
use crate::editor::layout::{self, LineDecorations, Metrics};
use crate::editor::theme::Theme;
use gpui_kit::gpui::{Pixels, Window};
use live_preview::Widget;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

/// Live-preview decorations of a standalone snippet (a table cell, a
/// callout's title or body), per line, cached by text: a streaming table
/// reparses every frame and its finished cells don't change.
#[derive(Default)]
pub struct Snippets(HashMap<String, Rc<Vec<LineDecorations>>>);

impl Snippets {
    fn get(&mut self, text: &str) -> Rc<Vec<LineDecorations>> {
        if let Some(cached) = self.0.get(text) {
            return cached.clone();
        }
        let tree = markdown::parse(text);
        let decorations = live_preview::preview_decorations(text, &tree, &live_preview::PreviewInput::default());
        let lines = crate::editor::view::split_lines(text);
        let mut split = layout::split_decorations(&decorations, &lines);
        crate::editor::blocks::snippet_formulas(text, &tree, &lines, &mut split);
        let result = Rc::new(split);
        if self.0.len() > 512 {
            self.0.clear();
        }
        self.0.insert(text.to_owned(), result.clone());
        result
    }
}

/// Tables and callouts as block widgets on their first line, the rest of
/// their lines hidden (`NoteEditor::apply_blocks` with nothing selected or
/// focused). `text` is the parsed part, which starts at `offset` in the
/// message; `lines` are its lines. Returns the blocks' local ranges.
pub fn apply_blocks(
    text: &str,
    tree: &markdown::Tree,
    lines: &[Range<u32>],
    split: &mut [LineDecorations],
    offset: u32,
    snippets: &mut Snippets,
) -> Vec<(u32, u32)> {
    let mut specs: Vec<BlockSpec> = Vec::new();
    for model in note_model::table::table_models(text, tree) {
        let mut rows = Vec::new();
        let mut cell_sources = Vec::new();
        for row in &model.rows {
            let mut cells = Vec::new();
            let mut sources = Vec::new();
            for cell in &row.cells {
                let shown = cell.text.replace("\\|", "|");
                let decorations = snippets.get(&shown).first().cloned().unwrap_or_default();
                cells.push((shown, decorations));
                sources.push(cell.from as u32 + offset);
            }
            rows.push(cells);
            cell_sources.push(sources);
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        model.source.hash(&mut hasher);
        specs.push(BlockSpec::new(
            model.from as u32,
            model.to as u32,
            hasher.finish(),
            BlockKind::Table(TableSpec { active: None, rows, align: model.align.clone(), cell_sources, read_only: true }),
        ));
    }
    for model in note_model::callouts::callout_models(text, tree) {
        let blocks = note_model::callouts::callout_blocks(text, tree, model);
        let Some(block) = blocks.first() else { continue };
        let (rgb, icon) = callout_look(block.header.style, &block.header.kind);
        let title = block.title.map(|(a, b)| text[a..b].to_owned()).unwrap_or_else(|| block.header.title.clone());
        // The body: its lines without the quote markers.
        let mut body_text = String::new();
        let mut starts = Vec::new();
        if let Some(body_from) = block.body_from {
            let mut pos = body_from;
            while pos < block.to {
                let end = text[pos..].find('\n').map(|i| pos + i).unwrap_or(text.len()).min(block.to);
                let mut line = &text[pos..end];
                for _ in 0..=block.depth {
                    let trimmed = line.trim_start_matches([' ']);
                    if let Some(rest) = trimmed.strip_prefix('>') {
                        line = rest.strip_prefix(' ').unwrap_or(rest);
                    }
                }
                starts.push(pos as u32 + offset);
                body_text.push_str(line);
                body_text.push('\n');
                pos = end + 1;
            }
            body_text.pop();
        }
        let decorations = if body_text.is_empty() { Rc::new(Vec::new()) } else { snippets.get(&body_text) };
        let body = crate::editor::view::split_lines(&body_text)
            .into_iter()
            .zip(decorations.iter().cloned())
            .zip(starts.iter().copied())
            .filter(|_| !body_text.is_empty())
            .map(|((range, decorations), source)| (body_text[range.start as usize..range.end as usize].to_owned(), decorations, source))
            .collect();
        let title_decorations = snippets.get(&title).first().cloned().unwrap_or_default();
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        text[model.from..model.to].hash(&mut hasher);
        specs.push(BlockSpec::new(
            model.from as u32,
            model.to as u32,
            hasher.finish(),
            BlockKind::Callout(CalloutSpec {
                rgb,
                icon,
                title,
                title_decorations,
                title_from: model.from as u32 + offset,
                foldable: !matches!(block.header.fold, note_model::callouts::CalloutFold::None),
                collapsed: matches!(block.header.fold, note_model::callouts::CalloutFold::Closed),
                body,
            }),
        ));
    }
    let mut owners = Vec::new();
    for mut spec in specs {
        let first = lines.partition_point(|line| line.end < spec.from);
        let Some(decorations) = split.get(first) else { continue };
        if decorations.hidden {
            continue;
        }
        let mut index = first + 1;
        while index < lines.len() && lines[index].start <= spec.to {
            split[index].hidden = true;
            index += 1;
        }
        owners.push((spec.from, spec.to));
        spec.from += offset;
        spec.to += offset;
        split[first].block = Some(Rc::new(spec));
    }
    owners
}

/// A formula on a line, typeset when the line is laid out.
#[derive(Clone, Debug, PartialEq)]
pub struct Formula {
    /// Line-relative source range.
    from: u32,
    to: u32,
    source: String,
    display: bool,
    /// A `$$` block replacing its lines: its message range.
    block: Option<(u32, u32, u32)>,
}

/// The formulas per line (`NoteEditor::apply_math`, unfocused): a `$$`
/// block hides the lines after its first; tables and callouts own theirs.
pub fn formulas(
    text: &str,
    tree: &markdown::Tree,
    lines: &[Range<u32>],
    split: &mut [LineDecorations],
    offset: u32,
    owners: &[(u32, u32)],
) -> Vec<Vec<Formula>> {
    let mut result: Vec<Vec<Formula>> = vec![Vec::new(); lines.len()];
    for region in live_preview::math_regions(text, tree) {
        if owners.iter().any(|&(from, to)| region.from >= from && region.to <= to) {
            continue;
        }
        let first = lines.partition_point(|line| line.end < region.from);
        let Some(decorations) = split.get(first) else { continue };
        if decorations.hidden || decorations.block.is_some() {
            continue;
        }
        let line = lines[first].clone();
        if region.block {
            let mut index = first + 1;
            while index < lines.len() && lines[index].start <= region.to {
                split[index].hidden = true;
                index += 1;
            }
            result[first].push(Formula {
                from: 0,
                to: line.end - line.start,
                source: region.source,
                display: true,
                block: Some((region.from + offset, region.to + offset, region.from + region.delimiter + offset)),
            });
        } else if region.to <= line.end {
            // A formula across lines stays source.
            result[first].push(Formula {
                from: region.from - line.start,
                to: region.to - line.start,
                source: region.source,
                display: region.display,
                block: None,
            });
        }
    }
    result
}

/// A line's decorations with its formulas typeset, `width` wide.
pub fn with_formulas(
    decorations: &LineDecorations,
    formulas: &[Formula],
    width: Pixels,
    theme: &Theme,
    metrics: Metrics,
    window: &mut Window,
) -> LineDecorations {
    let mut decorations = decorations.clone();
    // `.note-math .katex { font-size: 1.1em }` of the line's text: body size or a heading's.
    let scale = match decorations.style.heading {
        Some(1) => 2.,
        Some(2) => 1.5,
        Some(3) => 1.2,
        Some(5) => 0.83,
        Some(6) => 0.75,
        _ => 1.,
    };
    let text_size = metrics.font_size * scale;
    let color = decorations.style.heading.map_or(theme.text, |level| theme.heading(level));
    crate::editor::math::with_shared(|math| {
        math.set_error_style(crate::editor::math::ErrorStyle { body_family: theme.body_family.clone(), ..Default::default() });
        for formula in formulas {
            if let Some((from, to, caret)) = formula.block {
                let layout = math.layout_in(&formula.source, true, text_size, color, Some(width), window);
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                (&formula.source, layout.key).hash(&mut hasher);
                decorations.block = Some(Rc::new(BlockSpec::new(from, to, hasher.finish(), BlockKind::Math { layout, text_size, caret })));
                continue;
            }
            let layout = math.layout(&formula.source, formula.display, text_size, color, window);
            let (from, to) = (formula.from, formula.to);
            decorations.replacements.retain(|r| r.to <= from || r.from >= to);
            decorations.marks.retain(|m| m.to <= from || m.from >= to);
            let at = decorations.replacements.partition_point(|r| r.from < from);
            decorations.replacements.insert(
                at,
                live_preview::Replacement {
                    from,
                    to,
                    widget: Some(Widget::Math { source: formula.source.clone(), display: formula.display }),
                },
            );
            decorations.math.push((from, layout));
        }
    });
    decorations
}
