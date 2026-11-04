//! Compares `preview_decorations` with the Electron editor's own
//! `previewDecorations` on every case in `tests/golden/decorations.json`
//! (written by archive/electron/scripts/native-editor/decorations.golden.test.ts).

use live_preview::{
    CodeLine, Decorations, Guide, LineStyle, ListLine, MarkStyle, PreviewInput, SelectionRange,
    Widget,
};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Case {
    fixture: String,
    label: String,
    doc: String,
    anchor: u32,
    head: u32,
    focused: bool,
    /// Run with a media loader: embeds are widgets.
    #[serde(default)]
    media: bool,
    lines: Vec<JsLine>,
    marks: Vec<JsMark>,
    replacements: Vec<JsReplacement>,
}

#[derive(Deserialize)]
struct JsLine {
    at: u32,
    class: String,
    style: String,
    guides: Option<String>,
}

#[derive(Deserialize)]
struct JsMark {
    from: u32,
    to: u32,
    class: String,
    tag: Option<String>,
}

#[derive(Deserialize)]
struct JsReplacement {
    from: u32,
    to: u32,
    widget: Option<JsWidget>,
}

#[derive(Deserialize)]
#[serde(tag = "kind")]
enum JsWidget {
    Bullet { position: u32, number: Option<String> },
    Checkbox { from: u32, checked: bool },
    Link { from: u32, label: String, target: String, tag: Option<String> },
    Rule,
    Reminder { date: String, time: String, recurrence: Option<String> },
    /// A `MediaWidget`'s spec, after `embedSpec`.
    Embed {
        target: String,
        label: String,
        width: Option<u32>,
        height: Option<u32>,
        wiki: bool,
        reference: bool,
    },
    #[serde(other)]
    Other,
}

/// Embeds compare by their parsed spec: ours carry `embedSpec`'s arguments,
/// the JS its result, so both become the spec (packed into the label).
fn embed_widget(spec: &note_model::embeds::EmbedSpec) -> Widget {
    Widget::Embed {
        target: spec.target.clone(),
        label: format!("{} {:?} {:?} {}", spec.label, spec.width, spec.height, spec.reference),
        wiki: spec.wiki,
    }
}

fn our_widget(widget: &Widget) -> Widget {
    match widget {
        Widget::Embed { target, label, wiki } => embed_widget(&note_model::embeds::embed_spec(target, label, *wiki)),
        other => other.clone(),
    }
}

fn px(style: &str, name: &str) -> Option<f32> {
    let start = style.find(name)? + name.len();
    let rest = style[start..].trim_start_matches(':').trim_start();
    rest[..rest.find("px")?].trim().parse().ok()
}

fn line_style(line: &JsLine) -> LineStyle {
    let classes: Vec<&str> = line.class.split_whitespace().collect();
    let has = |c: &str| classes.contains(&c);
    let mut style = LineStyle::default();
    for level in 1..=6u8 {
        if has(&format!("lp-h{level}")) {
            style.heading = Some(level);
        }
    }
    style.quote = has("lp-quote");
    if has("lp-list") || has("lp-list-continuation") {
        style.list = Some(ListLine {
            indent: px(&line.style, "--list-indent").unwrap_or(0.),
            marker_width: px(&line.style, "--list-marker-width").unwrap_or(20.),
            continuation: has("lp-list-continuation") && !has("lp-list"),
        });
    }
    style.code = if has("lp-metadata") {
        Some(CodeLine::Metadata)
    } else if has("lp-table-source") {
        Some(CodeLine::TableSource)
    } else if has("lp-code-line") {
        Some(CodeLine::Code)
    } else {
        None
    };
    style.code_edge = has("lp-code-edge");
    if let Some(guides) = &line.guides {
        // Gradient stops per guide, in order: `transparent <top>` then
        // `… <bottom>, transparent <bottom>`.
        let gradients: Vec<&str> = line.style.split("linear-gradient(").skip(1).collect();
        for (index, guide) in guides.split_whitespace().enumerate() {
            let (anchor, x) = guide.split_once(':').expect("anchor:x");
            let gradient = gradients.get(index).copied().unwrap_or("");
            style.guides.push(Guide {
                x: x.parse().expect("x"),
                anchor: anchor.parse().expect("anchor"),
                first: gradient.contains("transparent 2px"),
                last: gradient.contains("calc(100% - 2px)"),
            });
        }
    }
    style
}

fn mark_style(mark: &JsMark) -> MarkStyle {
    match mark.class.as_str() {
        "lp-strong" => MarkStyle::Strong,
        "lp-emphasis" => MarkStyle::Emphasis,
        "lp-strike" => MarkStyle::Strike,
        "lp-inline-code" => MarkStyle::InlineCode,
        "lp-highlight" => MarkStyle::Highlight,
        "lp-task-done" => MarkStyle::TaskDone,
        "lp-mono" => MarkStyle::Mono,
        "note-tag" => MarkStyle::Tag {
            name: mark.tag.clone().unwrap_or_default(),
        },
        other => panic!("unknown mark class {other}"),
    }
}

fn widget(js: &JsWidget) -> Option<Widget> {
    Some(match js {
        JsWidget::Bullet { position, number } => Widget::Bullet {
            position: *position,
            number: number.clone(),
        },
        JsWidget::Checkbox { from, checked } => Widget::Checkbox {
            from: *from,
            checked: *checked,
        },
        JsWidget::Link {
            from,
            label,
            target,
            tag,
        } => Widget::Link {
            from: *from,
            label: label.clone(),
            target: target.clone(),
            tag: tag.clone(),
        },
        JsWidget::Rule => Widget::Rule,
        JsWidget::Reminder { date, time, recurrence } => Widget::Reminder {
            date: date.clone(),
            time: time.clone(),
            recurrence: recurrence.clone(),
        },
        JsWidget::Embed { target, label, width, height, wiki, reference } => {
            embed_widget(&note_model::embeds::EmbedSpec {
                target: target.clone(),
                label: label.clone(),
                width: *width,
                height: *height,
                wiki: *wiki,
                reference: *reference,
            })
        }
        JsWidget::Other => return None,
    })
}

/// The JS replacements merged as `finish` merges them (sorted by start,
/// longest first, overlaps unioned keeping the first widget).
fn merged_js(case: &Case) -> Vec<(u32, u32, Option<Widget>)> {
    let mut list: Vec<(u32, u32, Option<Widget>)> = case
        .replacements
        .iter()
        .map(|r| (r.from, r.to, r.widget.as_ref().and_then(widget)))
        .collect();
    list.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    let mut merged: Vec<(u32, u32, Option<Widget>)> = Vec::new();
    for item in list {
        if let Some(last) = merged.last_mut()
            && item.0 < last.1
        {
            last.1 = last.1.max(item.1);
            continue;
        }
        merged.push(item);
    }
    merged
}

fn describe(case: &Case) -> String {
    let media = if case.media { " with media" } else { "" };
    format!("{}{media} / {} (anchor {}, head {})", case.fixture, case.label, case.anchor, case.head)
}

fn compare(case: &Case, ours: &Decorations) -> Vec<String> {
    let mut problems = Vec::new();
    // Lines: only styled lines.
    let mut js_lines: BTreeMap<u32, LineStyle> = BTreeMap::new();
    for line in &case.lines {
        js_lines.insert(line.at, line_style(line));
    }
    let our_lines: BTreeMap<u32, LineStyle> = ours
        .lines
        .iter()
        .filter(|(_, style)| **style != LineStyle::default())
        .map(|(at, style)| (*at, style.clone()))
        .collect();
    for (at, style) in &js_lines {
        match our_lines.get(at) {
            Some(our) if our == style => {}
            other => problems.push(format!("line {at}: expected {style:?}, got {other:?}")),
        }
    }
    for at in our_lines.keys() {
        if !js_lines.contains_key(at) {
            problems.push(format!("line {at}: unexpected {:?}", our_lines[at]));
        }
    }
    // Marks, as sorted multisets.
    let mut js_marks: Vec<String> = case
        .marks
        .iter()
        .map(|m| format!("{}..{} {:?}", m.from, m.to, mark_style(m)))
        .collect();
    let mut our_marks: Vec<String> = ours
        .marks
        .iter()
        .map(|m| format!("{}..{} {:?}", m.from, m.to, m.style))
        .collect();
    js_marks.sort();
    our_marks.sort();
    if js_marks != our_marks {
        let missing: Vec<_> = js_marks.iter().filter(|m| !our_marks.contains(m)).collect();
        let extra: Vec<_> = our_marks.iter().filter(|m| !js_marks.contains(m)).collect();
        problems.push(format!("marks: missing {missing:?}, extra {extra:?}"));
    }
    // Replacements.
    let js = merged_js(case);
    let our: Vec<(u32, u32, Option<Widget>)> = ours
        .replacements
        .iter()
        .map(|r| (r.from, r.to, r.widget.as_ref().map(our_widget)))
        .collect();
    if js != our {
        let missing: Vec<_> = js.iter().filter(|r| !our.contains(r)).collect();
        let extra: Vec<_> = our.iter().filter(|r| !js.contains(r)).collect();
        problems.push(format!("replacements: missing {missing:?}, extra {extra:?}"));
    }
    problems
}

#[test]
fn matches_electron_previews() {
    let data = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/decorations.json"))
        .expect("golden decorations (run the generator)");
    let cases: Vec<Case> = serde_json::from_str(&data).expect("golden JSON");
    let mut failures = Vec::new();
    let mut failing_fixtures = BTreeMap::<String, usize>::new();
    for case in &cases {
        let tree = markdown::parse(&case.doc);
        let (from, to) = (case.anchor.min(case.head), case.anchor.max(case.head));
        let selection = [SelectionRange { from, to }];
        let ours = live_preview::preview_decorations(
            &case.doc,
            &tree,
            &PreviewInput {
                selection: &selection,
                focused: case.focused,
                base_depth: 0,
                focus_anchor: None,
                embeds: case.media,
                reading: false,
            },
        );
        let problems = compare(case, &ours);
        if !problems.is_empty() {
            *failing_fixtures.entry(format!("{}{}", case.fixture, if case.media { "+media" } else { "" })).or_default() += 1;
            if failures.len() < 12 {
                failures.push(format!("{}:\n  {}", describe(case), problems.join("\n  ")));
            }
        }
    }
    let failed: usize = failing_fixtures.values().sum();
    assert!(
        failed == 0,
        "{failed} of {} cases differ ({failing_fixtures:?}); first ones:\n{}",
        cases.len(),
        failures.join("\n")
    );
}
