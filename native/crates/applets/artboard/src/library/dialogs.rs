//! The library's small dialogs (`TextPrompt`, `Confirm`, `SmartFolderEditor`
//! and the importing notice in `LibraryView.tsx`): adding from an address,
//! renaming or merging a tag, deleting for good, and the smart folder's
//! rules. Each sits over the library; Escape or a click outside closes it.

use super::{LibraryModel, LibraryView};
use ::ui::menu::{DropdownMenu as _, PopupMenuItem};
use canvas_core::json::Value;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use library::controller::{SmartFolderDraft, ViewPatch};
use library::model::{FolderColor, Rule, RuleGroup, RuleNode};
use library::query::{Scope, Shape};

pub enum Dialog {
    Url { field: Entity<ui::TextInput> },
    RenameTag { tag: String, field: Entity<ui::TextInput> },
    ConfirmEmpty { ids: Option<Vec<String>> },
    Smart(Entity<SmartEditor>),
}

/// A one-line prompt whose Enter submits and Escape closes.
fn prompt_field(
    placeholder: &str,
    initial: &str,
    submit: fn(&mut LibraryView, String, &mut Window, &mut Context<LibraryView>),
    window: &mut Window,
    cx: &mut Context<LibraryView>,
) -> Entity<ui::TextInput> {
    let view = cx.entity().downgrade();
    let field = cx.new(|cx| {
        let mut field = super::text_field(placeholder, initial, 13., window, cx, |_, _, _| {});
        let this = cx.entity().downgrade();
        field.on_key(move |key, window, cx| {
            let Some(view) = view.upgrade() else { return false };
            match key {
                ui::InputKey::Escape => {
                    view.update(cx, |v, cx| v.close_dialog(window, cx));
                    true
                }
                ui::InputKey::Enter { .. } => {
                    let text = this.upgrade().map(|f| f.read(cx).text(cx)).unwrap_or_default();
                    view.update(cx, |v, cx| submit(v, text.trim().to_owned(), window, cx));
                    true
                }
                _ => false,
            }
        });
        field
    });
    ui::focus_input(&field, window, cx);
    field
}

fn submit_url(view: &mut LibraryView, value: String, window: &mut Window, cx: &mut Context<LibraryView>) {
    view.close_dialog(window, cx);
    if !value.is_empty() {
        view.model.update(cx, |m, cx| m.add_url(value, cx));
    }
}

fn submit_rename(view: &mut LibraryView, value: String, window: &mut Window, cx: &mut Context<LibraryView>) {
    let Some(Dialog::RenameTag { tag, .. }) = view.dialog.as_ref() else { return };
    let tag = tag.clone();
    view.close_dialog(window, cx);
    if !value.is_empty() {
        view.model.update(cx, |m, cx| m.act(cx, |c| c.rename_tag(&tag, &value)));
    }
}

fn confirm_empty(view: &mut LibraryView, window: &mut Window, cx: &mut Context<LibraryView>) {
    let Some(Dialog::ConfirmEmpty { ids }) = view.dialog.take() else { return };
    view.close_dialog(window, cx);
    view.model.update(cx, |m, cx| {
        let paths = m.act(cx, |c| c.empty_trash(ids.as_deref()));
        m.delete_files(paths, cx);
    });
}

/// The confirm dialog's Delete, for verification runs.
pub fn confirm_for_test(view: &mut LibraryView, window: &mut Window, cx: &mut Context<LibraryView>) {
    confirm_empty(view, window, cx);
}

impl Dialog {
    pub fn url_in(window: &mut Window, cx: &mut Context<LibraryView>) -> Dialog {
        Dialog::Url { field: prompt_field("https://…", "", submit_url, window, cx) }
    }

    pub fn rename_tag(tag: &str, window: &mut Window, cx: &mut Context<LibraryView>) -> Dialog {
        Dialog::RenameTag { tag: tag.to_owned(), field: prompt_field("", tag, submit_rename, window, cx) }
    }

    pub fn smart(
        model: Entity<LibraryModel>,
        id: Option<&str>,
        parent: Option<&str>,
        window: &mut Window,
        cx: &mut Context<LibraryView>,
    ) -> Dialog {
        let view = cx.entity().downgrade();
        Dialog::Smart(cx.new(|cx| SmartEditor::new(model, view, id, parent, window, cx)))
    }

    pub fn render(&self, cx: &mut Context<LibraryView>) -> AnyElement {
        let colors = *::ui::colors(cx);
        match self {
            Dialog::Url { field } => prompt(&colors, "Add from address", "Image or page address".into(), field.clone(), submit_url, cx),
            Dialog::RenameTag { tag, field } => {
                prompt(&colors, "Rename tag", format!("Rename “{tag}” to (an existing name merges them)"), field.clone(), submit_rename, cx)
            }
            Dialog::ConfirmEmpty { ids } => {
                let title = if ids.is_some() { "Delete permanently?" } else { "Empty the trash?" };
                backdrop(&colors, cx)
                    .child(
                        panel(&colors, 380.)
                            .id("library-confirm")
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child(title))
                            .child(
                                div()
                                    .text_color(colors.muted_foreground)
                                    .child("The files go to the system Trash, where they can still be recovered."),
                            )
                            .child(
                                h_flex()
                                    .justify_end()
                                    .gap(px(8.))
                                    .child(
                                        text_button("library-confirm-cancel", "Cancel", false, &colors)
                                            .on_click(cx.listener(|v, _, window, cx| v.close_dialog(window, cx))),
                                    )
                                    .child(
                                        text_button("library-confirm-delete", "Delete", true, &colors)
                                            .bg(colors.danger)
                                            .text_color(gpui_kit::white())
                                            .on_click(cx.listener(|v, _, window, cx| confirm_empty(v, window, cx))),
                                    ),
                            ),
                    )
                    .into_any_element()
            }
            Dialog::Smart(editor) => backdrop(&colors, cx).child(editor.clone()).into_any_element(),
        }
    }
}

fn backdrop(colors: &::ui::Colors, cx: &mut Context<LibraryView>) -> Stateful<Div> {
    let _ = colors;
    div()
        .id("library-dialog-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .bg(hsla(0., 0., 0., 0.35))
        .flex()
        .items_center()
        .justify_center()
        .on_click(cx.listener(|v, _, window, cx| v.close_dialog(window, cx)))
}

fn panel(colors: &::ui::Colors, width: f32) -> Div {
    v_flex()
        .w(px(width))
        .gap(px(12.))
        .p(px(18.))
        .rounded(px(12.))
        .bg(colors.surface)
        .border_1()
        .border_color(colors.border)
        .text_color(colors.foreground)
        .text_size(px(13.))
        .shadow_lg()
}

fn text_button(id: impl Into<ElementId>, label: &'static str, primary: bool, colors: &::ui::Colors) -> Stateful<Div> {
    div()
        .id(id)
        .px(px(14.))
        .py(px(6.))
        .rounded(px(7.))
        .border_1()
        .border_color(colors.border)
        .when(primary, |d| d.bg(colors.accent).text_color(colors.accent_foreground).border_color(transparent_black()))
        .when(!primary, |d| d.hover(|s| s.bg(colors.hover)))
        .cursor_pointer()
        .child(label)
}

fn prompt(
    colors: &::ui::Colors,
    title: &'static str,
    label: String,
    field: Entity<ui::TextInput>,
    submit: fn(&mut LibraryView, String, &mut Window, &mut Context<LibraryView>),
    cx: &mut Context<LibraryView>,
) -> AnyElement {
    let text = field.clone();
    backdrop(colors, cx)
        .child(
            panel(colors, 420.)
                .id("library-prompt")
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child(title))
                .child(div().text_color(colors.muted_foreground).text_size(px(12.)).child(label))
                .child(div().px(px(8.)).py(px(5.)).rounded(px(6.)).border_1().border_color(colors.border).bg(colors.document).child(field))
                .child(
                    h_flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            text_button("library-prompt-cancel", "Cancel", false, colors)
                                .on_click(cx.listener(|v, _, window, cx| v.close_dialog(window, cx))),
                        )
                        .child(text_button("library-prompt-ok", "OK", true, colors).on_click(cx.listener(move |v, _, window, cx| {
                            let value = text.read(cx).text(cx).trim().to_owned();
                            submit(v, value, window, cx);
                        }))),
                ),
        )
        .into_any_element()
}

/// The Eagle import's notice while it copies (`kind: 'importing'`).
pub fn importing(done: usize, total: usize, files: &str, colors: &::ui::Colors) -> impl IntoElement {
    div().absolute().inset_0().occlude().bg(hsla(0., 0., 0., 0.35)).flex().items_center().justify_center().child(
        panel(colors, 420.).child(div().child(format!("Importing the Eagle library… Files are copied into {files}."))).when(
            total > 0,
            |d| {
                let fraction = (done as f32 / total as f32).clamp(0., 1.);
                d.child(div().text_size(px(12.)).text_color(colors.muted_foreground).child(format!("{done} of {total}"))).child(
                    div()
                        .h(px(4.))
                        .w_full()
                        .rounded(px(2.))
                        .bg(colors.border)
                        .child(div().h_full().w(relative(fraction)).rounded(px(2.)).bg(colors.accent)),
                )
            },
        ),
    )
}

// ── The smart folder editor ────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq)]
enum Input {
    Text,
    Number,
    Date,
    Tags,
    Folders,
    Rating,
    Type,
    Shape,
    Color,
}

/// `ruleFields`: each property, its label, conditions and value input.
const RULE_FIELDS: &[(&str, &str, &[&str], Input)] = &[
    ("name", "Name", &["contains", "not-contains", "is", "is-not", "starts", "ends", "regex", "empty", "not-empty"], Input::Text),
    ("tags", "Tags", &["any", "all", "exactly", "none", "empty", "not-empty"], Input::Tags),
    ("folders", "Folders", &["any", "all", "none", "empty", "not-empty"], Input::Folders),
    ("folderName", "Folder name", &["contains", "is", "starts", "empty", "not-empty"], Input::Text),
    ("rating", "Rating", &["is", "is-not", "in"], Input::Rating),
    ("type", "Type", &["is", "is-not"], Input::Type),
    ("shape", "Shape", &["is", "is-not"], Input::Shape),
    ("color", "Colour", &["similar", "accurate", "grayscale"], Input::Color),
    ("note", "Notes", &["contains", "not-contains", "empty", "not-empty"], Input::Text),
    ("url", "Source address", &["contains", "not-contains", "starts", "empty", "not-empty"], Input::Text),
    ("width", "Width", &["gt", "gte", "lt", "lte", "eq", "between"], Input::Number),
    ("height", "Height", &["gt", "gte", "lt", "lte", "eq", "between"], Input::Number),
    ("size", "File size (MB)", &["gt", "lt", "between"], Input::Number),
    ("duration", "Duration (s)", &["gt", "lt", "between"], Input::Number),
    ("added", "Date added", &["within", "before", "after", "on"], Input::Date),
    ("modified", "Date modified", &["within", "before", "after", "on"], Input::Date),
];

const TYPES: [&str; 11] = ["image", "video", "audio", "pdf", "font", "png", "jpg", "gif", "webp", "svg", "mp4"];

fn op_label(op: &str) -> &'static str {
    match op {
        "contains" => "contains",
        "not-contains" => "does not contain",
        "is" => "is",
        "is-not" => "is not",
        "starts" => "starts with",
        "ends" => "ends with",
        "empty" => "is empty",
        "not-empty" => "is not empty",
        "regex" => "matches pattern",
        "any" => "has any of",
        "all" => "has all of",
        "exactly" => "is exactly",
        "none" => "has none of",
        "in" => "is one of",
        "eq" => "=",
        "gt" => ">",
        "gte" => "≥",
        "lt" => "<",
        "lte" => "≤",
        "between" => "is between",
        "on" => "is on",
        "within" => "in the last (days)",
        "before" => "is before",
        "after" => "is after",
        "similar" => "is similar to",
        "accurate" => "closely matches",
        "grayscale" => "is grayscale",
        _ => "?",
    }
}

fn spec(field: &str) -> &'static (&'static str, &'static str, &'static [&'static str], Input) {
    RULE_FIELDS.iter().find(|entry| entry.0 == field).unwrap_or(&RULE_FIELDS[0])
}

/// The rule's value as the inputs' text (`list` in the editor).
fn value_list(value: Option<&Value>) -> Vec<String> {
    let text = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => canvas_core::json::number(*n),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    };
    match value {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(list)) => list.iter().map(text).collect(),
        Some(v) => vec![text(v)],
    }
}

fn date_text(ms: &str) -> String {
    ms.parse::<f64>()
        .ok()
        .and_then(|ms| chrono::DateTime::from_timestamp_millis(ms as i64))
        .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// `new Date(`${value}T00:00`).getTime()`: local midnight.
fn date_ms(text: &str) -> Option<f64> {
    use chrono::TimeZone as _;
    let date = chrono::NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d").ok()?;
    chrono::Local.from_local_datetime(&date.and_hms_opt(0, 0, 0)?).earliest().map(|d| d.timestamp_millis() as f64)
}

/// `Number(text)`: blank is 0, junk is NaN (kept out of the rules as 0).
fn number(text: &str) -> f64 {
    let text = text.trim();
    if text.is_empty() { 0. } else { text.parse().unwrap_or(0.) }
}

struct RuleRow {
    rule: Rule,
    first: Entity<ui::TextInput>,
    second: Entity<ui::TextInput>,
}

pub struct SmartEditor {
    model: Entity<LibraryModel>,
    view: WeakEntity<LibraryView>,
    id: Option<String>,
    parent: Option<String>,
    color: Option<FolderColor>,
    not: bool,
    name: Entity<ui::TextInput>,
    all: bool,
    rows: Vec<RuleRow>,
    /// Nested groups (from Eagle) are kept as they are.
    kept: Vec<RuleNode>,
}

impl SmartEditor {
    fn new(
        model: Entity<LibraryModel>,
        view: WeakEntity<LibraryView>,
        id: Option<&str>,
        parent: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let folder = id.and_then(|id| model.read(cx).controller.data.smart_folders.iter().find(|f| f.id == id).cloned());
        let initial = folder.as_ref().map(|f| f.rules.clone()).unwrap_or(RuleGroup {
            all: true,
            not: false,
            rules: vec![RuleNode::Rule(Rule::new("tags", "any", Some(Value::Array(Vec::new()))))],
        });
        let this = cx.entity().downgrade();
        let name_text = folder.as_ref().map(|f| f.name.clone()).unwrap_or_else(|| "New smart folder".into());
        let name = cx.new(|cx| {
            let mut field = super::text_field("Smart folder name", &name_text, 14., window, cx, |_, _, _| {});
            let this = this.clone();
            field.on_key(move |key, window, cx| match key {
                ui::InputKey::Enter { .. } => {
                    let _ = this.update(cx, |e, cx| e.save(window, cx));
                    true
                }
                ui::InputKey::Escape => {
                    let _ = this.update(cx, |e, cx| e.close(window, cx));
                    true
                }
                _ => false,
            });
            field
        });
        ui::focus_input(&name, window, cx);
        let mut editor = SmartEditor {
            model,
            view,
            id: folder.as_ref().map(|f| f.id.clone()),
            parent: folder.as_ref().map(|f| f.parent.clone()).unwrap_or_else(|| parent.map(str::to_owned)),
            color: folder.as_ref().and_then(|f| f.color),
            not: initial.not,
            name,
            all: initial.all,
            rows: Vec::new(),
            kept: initial.rules.iter().filter(|r| matches!(r, RuleNode::Group(_))).cloned().collect(),
        };
        for node in initial.rules {
            if let RuleNode::Rule(rule) = node {
                editor.push(rule, window, cx);
            }
        }
        editor
    }

    fn push(&mut self, rule: Rule, window: &mut Window, cx: &mut Context<Self>) {
        let (first, second) = self.texts(&rule);
        let this = cx.entity().downgrade();
        let make = |text: &str, window: &mut Window, cx: &mut Context<Self>| {
            let this = this.clone();
            cx.new(|cx| {
                let mut field = super::text_field("", text, 12., window, cx, |_, _, _| {});
                field.on_key(move |key, window, cx| match key {
                    ui::InputKey::Escape => {
                        let _ = this.update(cx, |e, cx| e.close(window, cx));
                        true
                    }
                    ui::InputKey::Enter { .. } => {
                        let _ = this.update(cx, |e, cx| e.save(window, cx));
                        true
                    }
                    _ => false,
                });
                field
            })
        };
        let first = make(&first, window, cx);
        let second = make(&second, window, cx);
        self.rows.push(RuleRow { rule, first, second });
        cx.notify();
    }

    /// The value as the row's two text inputs show it.
    fn texts(&self, rule: &Rule) -> (String, String) {
        let list = value_list(rule.value.as_ref());
        let (_, _, _, input) = *spec(&rule.field);
        match input {
            Input::Tags | Input::Rating => (list.join(", "), String::new()),
            Input::Date if rule.op != "within" => (list.first().map(|ms| date_text(ms)).unwrap_or_default(), String::new()),
            Input::Date => (list.first().cloned().unwrap_or_else(|| "7".into()), String::new()),
            Input::Number => (list.first().cloned().unwrap_or_default(), list.get(1).cloned().unwrap_or_default()),
            Input::Color => (list.first().cloned().unwrap_or_else(|| "808080".into()), String::new()),
            _ => (list.first().cloned().unwrap_or_default(), String::new()),
        }
    }

    /// The row's value from its inputs, as the editor's `onChange`s set it.
    fn value(row: &RuleRow, cx: &App) -> Option<Value> {
        let (_, _, _, input) = *spec(&row.rule.field);
        let first = row.first.read(cx).text(cx);
        let second = row.second.read(cx).text(cx);
        let list = |text: &str| Value::Array(text.split(',').map(str::trim).filter(|s| !s.is_empty()).map(Value::from).collect());
        Some(match input {
            Input::Tags => list(&first),
            Input::Rating if row.rule.op == "in" => list(&first),
            Input::Rating => Value::from(first.trim()),
            Input::Folders | Input::Type | Input::Shape => return row.rule.value.clone(),
            Input::Color => Value::from(first.trim().trim_start_matches('#')),
            Input::Date if row.rule.op == "within" => Value::Array(vec![Value::Number(number(&first))]),
            Input::Date => Value::Array(vec![Value::Number(date_ms(&first)?)]),
            Input::Number => {
                let a = number(&first);
                let b = if row.rule.op == "between" && !second.trim().is_empty() { number(&second) } else { a };
                Value::Array(vec![Value::Number(a), Value::Number(b)])
            }
            Input::Text => Value::from(first),
        })
    }

    fn set_field(&mut self, i: usize, field: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let (_, _, ops, _) = *spec(field);
        let mut rule = Rule::new(field, ops[0], None);
        rule.unit = (field == "size").then(|| "mb".to_owned());
        let (first, second) = self.texts(&rule);
        let row = &mut self.rows[i];
        row.rule = rule;
        row.first.update(cx, |f, cx| f.set_text(&first, window, cx));
        row.second.update(cx, |f, cx| f.set_text(&second, window, cx));
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut rules: Vec<RuleNode> = self
            .rows
            .iter()
            .map(|row| {
                let mut rule = row.rule.clone();
                let none = matches!(rule.op.as_str(), "empty" | "not-empty" | "grayscale");
                if !none {
                    rule.value = Self::value(row, cx).or(rule.value);
                }
                RuleNode::Rule(rule)
            })
            .collect();
        rules.extend(self.kept.iter().cloned());
        let name = self.name.read(cx).text(cx).trim().to_owned();
        let draft = SmartFolderDraft {
            id: self.id.clone(),
            name: if name.is_empty() { "Smart folder".into() } else { name },
            parent: self.parent.clone(),
            color: self.color,
            rules: RuleGroup { all: self.all, not: self.not, rules },
        };
        let id = self.model.update(cx, |m, cx| m.act(cx, |c| c.save_smart_folder(draft)));
        self.model.update(cx, |m, cx| m.act(cx, |c| c.set_view(ViewPatch { scope: Some(Scope::Smart { id }), ..Default::default() })));
        self.close(window, cx);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.view.clone();
        window.defer(cx, move |window, cx| {
            let _ = view.update(cx, |v, cx| v.close_dialog(window, cx));
        });
    }

    fn rule_row(&self, i: usize, colors: &::ui::Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let row = &self.rows[i];
        let (_, label, ops, input) = *spec(&row.rule.field);
        let none = matches!(row.rule.op.as_str(), "empty" | "not-empty" | "grayscale");
        let this = cx.entity();
        let select = |id: SharedString, text: String| {
            Button::new(id).outline().with_size(gpui_kit::component::Size::Small).child(
                h_flex()
                    .gap(px(4.))
                    .text_size(px(12.))
                    .child(text)
                    .child(::ui::Icon::new("chevron-down").size_px(px(11.)).color(colors.muted_foreground)),
            )
        };
        let property = {
            let this = this.clone();
            select(format!("library-rule-field-{i}").into(), label.to_owned()).dropdown_menu(move |mut menu, _, _| {
                for (field, label, _, _) in RULE_FIELDS {
                    let this = this.clone();
                    menu = menu.item(
                        PopupMenuItem::new(*label)
                            .on_click(move |_, window, cx| this.update(cx, |e, cx| e.set_field(i, field, window, cx))),
                    );
                }
                menu
            })
        };
        let condition = {
            let this = this.clone();
            select(format!("library-rule-op-{i}").into(), op_label(&row.rule.op).to_owned()).dropdown_menu(move |mut menu, _, _| {
                for op in ops {
                    let this = this.clone();
                    menu = menu.item(PopupMenuItem::new(op_label(op)).on_click(move |_, _, cx| {
                        this.update(cx, |e, cx| {
                            e.rows[i].rule.op = (*op).to_owned();
                            cx.notify();
                        })
                    }));
                }
                menu
            })
        };
        let field_box = |field: Entity<ui::TextInput>, width: f32| {
            div().w(px(width)).px(px(8.)).py(px(4.)).rounded(px(6.)).border_1().border_color(colors.border).bg(colors.document).child(field)
        };
        let value: Option<AnyElement> = (!none).then(|| {
            let list = value_list(row.rule.value.as_ref());
            let choose = |options: Vec<(String, String)>, current: String| {
                let this = this.clone();
                select(format!("library-rule-value-{i}").into(), current).dropdown_menu(move |mut menu, _, _| {
                    for (value, label) in &options {
                        let (this, value) = (this.clone(), value.clone());
                        let folders = input == Input::Folders;
                        menu = menu.item(PopupMenuItem::new(label.clone()).on_click(move |_, _, cx| {
                            this.update(cx, |e, cx| {
                                e.rows[i].rule.value = Some(if folders {
                                    Value::Array(vec![Value::from(value.as_str())])
                                } else {
                                    Value::from(value.as_str())
                                });
                                cx.notify();
                            })
                        }));
                    }
                    menu
                })
            };
            match input {
                Input::Folders => {
                    let folders = self.model.read(cx).controller.data.folders.clone();
                    let current = list
                        .first()
                        .and_then(|id| folders.iter().find(|f| f.id == *id))
                        .map(|f| f.name.clone())
                        .unwrap_or_else(|| "Choose…".into());
                    choose(folders.iter().map(|f| (f.id.clone(), f.name.clone())).collect(), current).into_any_element()
                }
                Input::Type => choose(
                    TYPES.iter().map(|t| (t.to_string(), t.to_string())).collect(),
                    list.first().cloned().unwrap_or_else(|| "image".into()),
                )
                .into_any_element(),
                Input::Shape => {
                    let current = list
                        .first()
                        .and_then(|s| Shape::ALL.into_iter().find(|shape| shape.as_str() == s))
                        .unwrap_or(Shape::Landscape)
                        .label()
                        .to_owned();
                    choose(Shape::ALL.iter().map(|s| (s.as_str().to_owned(), s.label().to_owned())).collect(), current).into_any_element()
                }
                Input::Number if row.rule.op == "between" => h_flex()
                    .gap(px(6.))
                    .child(field_box(row.first.clone(), 80.))
                    .child("and")
                    .child(field_box(row.second.clone(), 80.))
                    .into_any_element(),
                Input::Number => field_box(row.first.clone(), 100.).into_any_element(),
                Input::Date if row.rule.op == "within" => field_box(row.first.clone(), 80.).into_any_element(),
                Input::Date => field_box(row.first.clone(), 120.).into_any_element(),
                Input::Color => h_flex()
                    .gap(px(6.))
                    .child(div().size(px(18.)).rounded(px(4.)).border_1().border_color(colors.border).bg(gpui_kit::rgb(
                        list.first().filter(|h| h.len() == 6).and_then(|h| u32::from_str_radix(h, 16).ok()).unwrap_or(0x808080),
                    )))
                    .child(field_box(row.first.clone(), 90.))
                    .into_any_element(),
                _ => field_box(row.first.clone(), 180.).into_any_element(),
            }
        });
        h_flex().gap(px(6.)).child(property).child(condition).children(value).child(div().flex_1()).child(
            ::ui::Button::new(SharedString::from(format!("library-rule-remove-{i}")))
                .icon("x")
                .quiet()
                .small()
                .tooltip("Remove rule")
                .on_click(cx.listener(move |e, _, _, cx| {
                    e.rows.remove(i);
                    cx.notify();
                })),
        )
    }
}

impl Render for SmartEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = *::ui::colors(cx);
        let count = self.model.read(cx).controller.data.items.iter().filter(|i| i.deleted.is_none_or(|d| d == 0.)).count();
        let kept = self.kept.len();
        let this = cx.entity();
        let matching = Button::new("library-smart-match")
            .outline()
            .with_size(gpui_kit::component::Size::Small)
            .child(if self.all { "all" } else { "any" })
            .dropdown_menu(move |menu, _, _| {
                let (a, b) = (this.clone(), this.clone());
                menu.item(PopupMenuItem::new("all").on_click(move |_, _, cx| {
                    a.update(cx, |e, cx| {
                        e.all = true;
                        cx.notify();
                    })
                }))
                .item(PopupMenuItem::new("any").on_click(move |_, _, cx| {
                    b.update(cx, |e, cx| {
                        e.all = false;
                        cx.notify();
                    })
                }))
            });
        let rows: Vec<_> = (0..self.rows.len()).map(|i| self.rule_row(i, &colors, cx).into_any_element()).collect();
        panel(&colors, 640.)
            .id("library-smart")
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                h_flex().gap(px(8.)).child(::ui::Icon::new("sparkles").color(colors.accent)).child(
                    div()
                        .flex_1()
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.document)
                        .child(self.name.clone()),
                ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .text_color(colors.muted_foreground)
                    .child("Items match when they meet")
                    .child(matching)
                    .child(format!(
                        "of these rules{}. {count} items in the library.",
                        if kept > 0 {
                            format!(" (plus {kept} imported rule group{})", if kept > 1 { "s" } else { "" })
                        } else {
                            String::new()
                        }
                    )),
            )
            .child(v_flex().gap(px(6.)).children(rows))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        text_button("library-smart-add", "Add rule", false, &colors).on_click(
                            cx.listener(|e, _, window, cx| e.push(Rule::new("name", "contains", Some(Value::from(""))), window, cx)),
                        ),
                    )
                    .child(div().flex_1())
                    .child(
                        text_button("library-smart-cancel", "Cancel", false, &colors)
                            .on_click(cx.listener(|e, _, window, cx| e.close(window, cx))),
                    )
                    .child(
                        text_button("library-smart-save", "Save", true, &colors)
                            .on_click(cx.listener(|e, _, window, cx| e.save(window, cx))),
                    ),
            )
    }
}
