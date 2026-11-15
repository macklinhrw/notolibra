//! ipywidgets in notebooks, drawn natively (October 31, 2026; docs/code.md,
//! Notebooks → Widgets): the widget protocol (2.x, ipywidgets 8) over the
//! kernel's comms, with the app's own controls instead of JupyterLab's
//! JavaScript.
//!
//! - **Models** arrive as `comm_open` on the `jupyter.widget` target (their
//!   state, with binary buffers at `buffer_paths`) and change by `comm_msg`
//!   `update`/`echo_update`. A control the user changes sends its new state
//!   back as an `update`; a button sends `{"event": "click"}`.
//! - **Views:** an output with `application/vnd.jupyter.widget-view+json`
//!   draws its model; models reference each other as `IPY_MODEL_<id>`
//!   (boxes' children, layouts).
//! - **The Output widget** (what `interact` and `with out:` use): outputs
//!   whose request is its `msg_id` go to it instead of the cell.
//! - Widgets from other packages (their own JavaScript: ipympl, plotly's
//!   FigureWidget, ipyleaflet) say so; their outputs' other forms show.

use super::NotebookView;
use ::ui::prelude::*;
use gpui_kit::{prelude::FluentBuilder as _, *};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;

pub const WIDGET_VIEW: &str = "application/vnd.jupyter.widget-view+json";

/// One widget model: its state as the kernel last said (and the app since
/// changed), and what the app keeps beside it.
pub struct WidgetModel {
    pub state: Map<String, Value>,
    /// Binary state (an Image widget's `value`), by its key.
    pub buffers: HashMap<String, Vec<u8>>,
    /// An Output widget's outputs.
    pub outputs: Vec<Value>,
    /// Clear the outputs when the next one arrives (`clear_output(wait=True)`).
    pub clear_next: bool,
    /// A text control's field, made at the next draw.
    pub field: Option<Entity<::ui::TextInput>>,
    /// The value the field last showed (to notice the kernel changing it).
    pub shown: String,
    pub image: Option<Option<Arc<RenderImage>>>,
}

impl WidgetModel {
    fn new(state: Map<String, Value>) -> WidgetModel {
        WidgetModel {
            state,
            buffers: HashMap::new(),
            outputs: Vec::new(),
            clear_next: false,
            field: None,
            shown: String::new(),
            image: None,
        }
    }

    pub fn name(&self) -> &str {
        self.state.get("_model_name").and_then(Value::as_str).unwrap_or("")
    }

    fn text(&self, key: &str) -> String {
        self.state.get(key).and_then(Value::as_str).unwrap_or("").to_owned()
    }

    fn number(&self, key: &str) -> f64 {
        self.state.get(key).and_then(Value::as_f64).unwrap_or(0.)
    }

    fn flag(&self, key: &str) -> bool {
        self.state.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    /// Text controls: a field, its value committed on Return (or as typed).
    fn is_text(&self) -> bool {
        matches!(
            self.name(),
            "TextModel"
                | "PasswordModel"
                | "TextareaModel"
                | "ComboboxModel"
                | "IntTextModel"
                | "FloatTextModel"
                | "BoundedIntTextModel"
                | "BoundedFloatTextModel"
                | "ColorPickerModel"
                | "DatePickerModel"
        )
    }

    fn value_text(&self) -> String {
        match self.state.get("value") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(other) => other.to_string(),
        }
    }
}

/// `IPY_MODEL_<id>` → `<id>`.
fn model_ref(value: &Value) -> Option<&str> {
    value.as_str().map(|s| s.strip_prefix("IPY_MODEL_").unwrap_or(s))
}

/// Puts binary buffers into state at their paths (`buffer_paths`): only
/// top-level keys are kept apart (`value` of an Image).
fn take_buffers(data: &Value, buffers: Vec<Vec<u8>>) -> HashMap<String, Vec<u8>> {
    let paths = data.get("buffer_paths").and_then(Value::as_array).cloned().unwrap_or_default();
    paths
        .iter()
        .zip(buffers)
        .filter_map(|(path, bytes)| path.as_array().and_then(|p| p.first()).and_then(Value::as_str).map(|key| (key.to_owned(), bytes)))
        .collect()
}

/// A number as a readout: integers plainly, others to two places.
fn readout(value: f64, integer: bool) -> String {
    if integer {
        format!("{}", value.round() as i64)
    } else {
        let s = format!("{value:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

impl NotebookView {
    /// A `comm_open`: a widget model when its target is `jupyter.widget`.
    pub(super) fn comm_open(&mut self, comm_id: String, target: &str, data: Value, buffers: Vec<Vec<u8>>) {
        if target != "jupyter.widget" {
            return;
        }
        let state = data.get("state").and_then(Value::as_object).cloned().unwrap_or_default();
        let mut model = WidgetModel::new(state);
        model.buffers = take_buffers(&data, buffers);
        self.widgets.insert(comm_id, model);
    }

    /// A `comm_msg`: a model's state changed.
    pub(super) fn comm_msg(&mut self, comm_id: &str, data: Value, buffers: Vec<Vec<u8>>) {
        let Some(model) = self.widgets.get_mut(comm_id) else { return };
        match data.get("method").and_then(Value::as_str) {
            Some("update" | "echo_update") => {
                if let Some(state) = data.get("state").and_then(Value::as_object) {
                    for (key, value) in state {
                        model.state.insert(key.clone(), value.clone());
                    }
                }
                let new = take_buffers(&data, buffers);
                if !new.is_empty() {
                    model.image = None;
                }
                model.buffers.extend(new);
            }
            _ => {}
        }
    }

    /// The Output widget capturing outputs of request `parent`, if any.
    pub(super) fn capturing(&self, parent: &str) -> Option<String> {
        self.widgets
            .iter()
            .find(|(_, m)| m.name() == "OutputModel" && m.state.get("msg_id").and_then(Value::as_str) == Some(parent))
            .map(|(id, _)| id.clone())
    }

    /// The user changed a widget: its state here, then the kernel's.
    fn widget_set(&mut self, id: &str, patch: Map<String, Value>, cx: &mut Context<Self>) {
        if let Some(model) = self.widgets.get_mut(id) {
            for (key, value) in &patch {
                model.state.insert(key.clone(), value.clone());
            }
        }
        if let Some(kernel) = &self.kernel {
            kernel.comm_msg(id, json!({"method": "update", "state": Value::Object(patch), "buffer_paths": []}), Vec::new());
        }
        cx.notify();
    }

    pub fn widgets_for_test(&self) -> Vec<(String, String)> {
        self.widgets.iter().map(|(id, m)| (id.clone(), m.name().to_owned())).collect()
    }

    pub fn widget_state_for_test(&self, id: &str, key: &str) -> Option<Value> {
        self.widgets.get(id)?.state.get(key).cloned()
    }

    pub fn widget_outputs_for_test(&self, id: &str) -> Vec<Value> {
        self.widgets.get(id).map(|m| m.outputs.clone()).unwrap_or_default()
    }

    /// As the user changing a control.
    pub fn widget_set_for_test(&mut self, id: &str, key: &str, value: Value, cx: &mut Context<Self>) {
        let mut patch = Map::new();
        patch.insert(key.to_owned(), value);
        self.widget_set(id, patch, cx);
    }

    pub fn widget_click_for_test(&mut self, id: &str) {
        self.widget_click(id);
    }

    fn widget_click(&mut self, id: &str) {
        if let Some(kernel) = &self.kernel {
            kernel.comm_msg(id, json!({"method": "custom", "content": {"event": "click"}}), Vec::new());
        }
    }

    /// Makes the fields text widgets need (drawing needs the window), and
    /// shows values the kernel changed.
    pub(super) fn prepare_widgets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.widgets.iter().filter(|(_, m)| m.is_text()).map(|(id, _)| id.clone()).collect();
        for id in ids {
            let (value, has_field) = {
                let model = &self.widgets[&id];
                (model.value_text(), model.field.is_some())
            };
            if !has_field {
                let weak = cx.entity().downgrade();
                let typed_id = id.clone();
                let placeholder = self.widgets[&id].text("placeholder");
                let field = cx.new(|cx| {
                    let changed = weak.clone();
                    let changed_id = typed_id.clone();
                    let mut input = ::ui::TextInput::new(&placeholder, &value, window, cx, move |text, _, cx| {
                        // Text widgets with continuous_update send as typed.
                        let _ = changed.update(cx, |this, cx| {
                            let live = this.widgets.get(&changed_id).is_some_and(|m| {
                                m.flag("continuous_update")
                                    && matches!(m.name(), "TextModel" | "TextareaModel" | "PasswordModel" | "ComboboxModel")
                            });
                            if let Some(model) = this.widgets.get_mut(&changed_id) {
                                model.shown = text.clone();
                            }
                            if live {
                                this.send_text(&changed_id, &text, cx);
                            }
                        });
                    });
                    let entered = weak.clone();
                    let entered_id = typed_id.clone();
                    input.on_key(move |key, _, cx| {
                        if !matches!(key, ::ui::InputKey::Enter { .. }) {
                            return false;
                        }
                        let _ = entered.update(cx, |this, cx| {
                            let text = this.widgets.get(&entered_id).map(|m| m.shown.clone()).unwrap_or_default();
                            this.send_text(&entered_id, &text, cx);
                        });
                        true
                    });
                    input
                });
                if let Some(model) = self.widgets.get_mut(&id) {
                    model.field = Some(field);
                    model.shown = value;
                }
            } else if let Some(model) = self.widgets.get_mut(&id)
                && model.shown != value
                && let Some(field) = model.field.clone()
            {
                // The kernel set a new value.
                model.shown = value.clone();
                field.update(cx, |input, cx| input.set_text(&value, window, cx));
            }
        }
    }

    /// A text widget's value, as its type has it (numbers parsed, clamped by bounds).
    fn send_text(&mut self, id: &str, text: &str, cx: &mut Context<Self>) {
        let Some(model) = self.widgets.get(id) else { return };
        let value = match model.name() {
            "IntTextModel" | "BoundedIntTextModel" => match text.trim().parse::<f64>() {
                Ok(n) => {
                    let n = if model.name() == "BoundedIntTextModel" { n.clamp(model.number("min"), model.number("max")) } else { n };
                    json!(n.round() as i64)
                }
                Err(_) => return,
            },
            "FloatTextModel" | "BoundedFloatTextModel" => match text.trim().parse::<f64>() {
                Ok(n) => json!(if model.name() == "BoundedFloatTextModel" { n.clamp(model.number("min"), model.number("max")) } else { n }),
                Err(_) => return,
            },
            _ => json!(text),
        };
        let mut patch = Map::new();
        patch.insert("value".into(), value);
        self.widget_set(id, patch, cx);
    }

    /// The widget a view output names, or `None` when its model isn't here
    /// (the kernel restarted, or the notebook was reopened).
    pub(super) fn widget_view(
        &self,
        data: &Map<String, Value>,
        width: Pixels,
        c: &::ui::Colors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let id = data.get(WIDGET_VIEW)?.get("model_id")?.as_str()?;
        self.widgets.contains_key(id).then(|| self.widget(id, width, 0, c, cx))
    }

    fn widget(&self, id: &str, width: Pixels, depth: usize, c: &::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let Some(model) = self.widgets.get(id) else { return div().into_any_element() };
        if depth > 32 {
            return div().into_any_element();
        }
        // Its layout: hidden widgets aren't drawn.
        let layout = model.state.get("layout").and_then(model_ref).and_then(|l| self.widgets.get(l));
        if layout.is_some_and(|l| l.text("display") == "none" || l.text("visibility") == "hidden") {
            return div().into_any_element();
        }
        let key = |part: &str| SharedString::from(format!("w-{part}-{id}"));
        let disabled = model.flag("disabled");
        let description = model.text("description");
        let labelled = |control: AnyElement| -> AnyElement {
            if description.is_empty() {
                return control;
            }
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .w(px(110.))
                        .flex_none()
                        .text_size(px(12.5))
                        .text_color(c.foreground)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(description.clone()),
                )
                .child(div().flex_1().min_w_0().child(control))
                .into_any_element()
        };
        let children = |this: &Self, cx: &mut Context<Self>| -> Vec<AnyElement> {
            model
                .state
                .get("children")
                .and_then(Value::as_array)
                .map(|list| list.iter().filter_map(model_ref).map(|child| this.widget(child, width, depth + 1, c, cx)).collect())
                .unwrap_or_default()
        };
        let integer = model.name().starts_with("Int") || model.name().starts_with("BoundedInt");
        let name = model.name().to_owned();
        match name.as_str() {
            "HBoxModel" | "GridBoxModel" => {
                div().flex().flex_wrap().items_start().gap(px(10.)).children(children(self, cx)).into_any_element()
            }
            "VBoxModel" | "BoxModel" => div().flex().flex_col().items_start().gap(px(8.)).children(children(self, cx)).into_any_element(),
            "TabModel" | "StackModel" | "AccordionModel" => {
                let kids = model.state.get("children").and_then(Value::as_array).cloned().unwrap_or_default();
                let titles: Vec<String> = (0..kids.len())
                    .map(|i| {
                        model
                            .state
                            .get("titles")
                            .and_then(|t| t.get(i))
                            .and_then(Value::as_str)
                            .filter(|t| !t.is_empty())
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("{}", i + 1))
                    })
                    .collect();
                let selected = model.state.get("selected_index").and_then(Value::as_u64).map(|i| i as usize);
                let body = selected.and_then(|i| kids.get(i)).and_then(model_ref).map(|child| self.widget(child, width, depth + 1, c, cx));
                let chosen = id.to_owned();
                let picker: Option<AnyElement> = match name.as_str() {
                    "StackModel" => None,
                    _ => Some(
                        Tabs::new(key("tabs"))
                            .tabs(titles.clone())
                            .selected(selected.unwrap_or(0))
                            .on_change(cx.listener(move |this, index: &usize, _, cx| {
                                let mut patch = Map::new();
                                patch.insert("selected_index".into(), json!(index));
                                this.widget_set(&chosen, patch, cx);
                            }))
                            .into_any_element(),
                    ),
                };
                div().flex().flex_col().gap(px(8.)).children(picker).children(body).into_any_element()
            }
            "IntSliderModel" | "FloatSliderModel" | "FloatLogSliderModel" | "SelectionSliderModel" => {
                let log = name == "FloatLogSliderModel";
                let selection = name == "SelectionSliderModel";
                let labels: Vec<String> = model
                    .state
                    .get("_options_labels")
                    .and_then(Value::as_array)
                    .map(|l| l.iter().filter_map(Value::as_str).map(str::to_owned).collect())
                    .unwrap_or_default();
                let (min, max, step, value) = if selection {
                    (0., labels.len().saturating_sub(1) as f64, 1., model.number("index"))
                } else if log {
                    let base = model.state.get("base").and_then(Value::as_f64).unwrap_or(10.);
                    (
                        model.number("min"),
                        model.number("max"),
                        model.number("step").max(1e-9),
                        model.number("value").max(f64::MIN_POSITIVE).log(base),
                    )
                } else {
                    (
                        model.number("min"),
                        model.number("max"),
                        model.number("step").max(if integer { 1. } else { 1e-9 }),
                        model.number("value"),
                    )
                };
                let shown = if selection {
                    labels.get(value as usize).cloned().unwrap_or_default()
                } else if log {
                    readout(model.number("value"), false)
                } else {
                    readout(value, integer)
                };
                let continuous = model.state.get("continuous_update").and_then(Value::as_bool).unwrap_or(true);
                let target = id.to_owned();
                let base = model.state.get("base").and_then(Value::as_f64).unwrap_or(10.);
                let set = move |this: &mut Self, v: f32, cx: &mut Context<Self>| {
                    let mut patch = Map::new();
                    if selection {
                        patch.insert("index".into(), json!(v.round() as i64));
                    } else if log {
                        patch.insert("value".into(), json!(base.powf(v as f64)));
                    } else if integer {
                        patch.insert("value".into(), json!(v.round() as i64));
                    } else {
                        patch.insert("value".into(), json!(v as f64));
                    }
                    this.widget_set(&target, patch, cx);
                };
                let set_commit = set.clone();
                let mut slider =
                    Slider::new(key("slider"), value as f32).range(min as f32, max as f32).step(step as f32).disabled(disabled);
                slider = if continuous {
                    slider.on_change(cx.listener(move |this, v: &f32, _, cx| set(this, *v, cx)))
                } else {
                    slider.on_commit(cx.listener(move |this, v: &f32, _, cx| set_commit(this, *v, cx)))
                };
                labelled(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .w(px(360.))
                        .child(div().flex_1().child(slider))
                        .when(model.state.get("readout").and_then(Value::as_bool).unwrap_or(true), |d| {
                            d.child(
                                div().min_w(px(44.)).text_size(px(12.5)).font_family(SharedString::from(crate::code::MONO)).child(shown),
                            )
                        })
                        .into_any_element(),
                )
            }
            "IntRangeSliderModel" | "FloatRangeSliderModel" => {
                let range = model.state.get("value").and_then(Value::as_array).cloned().unwrap_or_default();
                let (lo, hi) = (range.first().and_then(Value::as_f64).unwrap_or(0.), range.get(1).and_then(Value::as_f64).unwrap_or(0.));
                let (min, max, step) =
                    (model.number("min"), model.number("max"), model.number("step").max(if integer { 1. } else { 1e-9 }));
                let end = |which: usize, v: f64, this: &Self, cx: &mut Context<Self>| -> AnyElement {
                    let target = id.to_owned();
                    let _ = this;
                    Slider::new(SharedString::from(format!("w-range{which}-{target}")), v as f32)
                        .range(min as f32, max as f32)
                        .step(step as f32)
                        .disabled(disabled)
                        .on_change(cx.listener(move |this, v: &f32, _, cx| {
                            let mut pair = [lo, hi];
                            pair[which] = *v as f64;
                            if pair[0] > pair[1] {
                                pair.swap(0, 1);
                            }
                            let value = if integer { json!([pair[0].round() as i64, pair[1].round() as i64]) } else { json!(pair) };
                            let mut patch = Map::new();
                            patch.insert("value".into(), value);
                            this.widget_set(&target, patch, cx);
                        }))
                        .into_any_element()
                };
                labelled(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .max_w(px(520.))
                        .child(div().flex_1().child(end(0, lo, self, cx)))
                        .child(div().flex_1().child(end(1, hi, self, cx)))
                        .child(div().text_size(px(12.5)).font_family(SharedString::from(crate::code::MONO)).child(format!(
                            "{} – {}",
                            readout(lo, integer),
                            readout(hi, integer)
                        )))
                        .into_any_element(),
                )
            }
            _ if model.is_text() => match &model.field {
                Some(field) => labelled(div().w(px(240.)).child(TextField::input(field)).into_any_element()),
                None => div().into_any_element(),
            },
            "CheckboxModel" => {
                let target = id.to_owned();
                Checkbox::new(key("check"))
                    .checked(model.flag("value"))
                    .label(description.clone())
                    .disabled(disabled)
                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                        let mut patch = Map::new();
                        patch.insert("value".into(), json!(on));
                        this.widget_set(&target, patch, cx);
                    }))
                    .into_any_element()
            }
            "ToggleButtonModel" => {
                let target = id.to_owned();
                let on = model.flag("value");
                Button::new(key("toggle"))
                    .label(description.clone())
                    .outline()
                    .small()
                    .selected(on)
                    .disabled(disabled)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let mut patch = Map::new();
                        patch.insert("value".into(), json!(!on));
                        this.widget_set(&target, patch, cx);
                    }))
                    .into_any_element()
            }
            "ValidModel" => {
                let ok = model.flag("value");
                labelled(Icon::new(if ok { "check" } else { "x" }).color(if ok { c.success } else { c.danger }).into_any_element())
            }
            "DropdownModel" | "SelectModel" | "RadioButtonsModel" | "ToggleButtonsModel" => {
                let labels: Vec<String> = model
                    .state
                    .get("_options_labels")
                    .and_then(Value::as_array)
                    .map(|l| l.iter().filter_map(Value::as_str).map(str::to_owned).collect())
                    .unwrap_or_default();
                let index = model.state.get("index").and_then(Value::as_u64).map(|i| i as usize);
                let target = id.to_owned();
                let choose = cx.listener(move |this, index: &usize, _, cx| {
                    let mut patch = Map::new();
                    patch.insert("index".into(), json!(index));
                    this.widget_set(&target, patch, cx);
                });
                let control = match name.as_str() {
                    "RadioButtonsModel" => RadioGroup::new(key("radio"))
                        .options(labels.clone())
                        .selected(index)
                        .disabled(disabled)
                        .on_change(choose)
                        .into_any_element(),
                    "ToggleButtonsModel" => Segmented::new(key("toggles"))
                        .segments(labels.clone())
                        .selected(index.unwrap_or(usize::MAX))
                        .small()
                        .on_change(choose)
                        .into_any_element(),
                    _ => Select::new(key("select"))
                        .options(labels.clone())
                        .selected(index)
                        .small()
                        .w(px(220.))
                        .disabled(disabled)
                        .on_change(choose)
                        .into_any_element(),
                };
                labelled(control)
            }
            "SelectMultipleModel" => {
                let labels: Vec<String> = model
                    .state
                    .get("_options_labels")
                    .and_then(Value::as_array)
                    .map(|l| l.iter().filter_map(Value::as_str).map(str::to_owned).collect())
                    .unwrap_or_default();
                let chosen: Vec<u64> = model
                    .state
                    .get("index")
                    .and_then(Value::as_array)
                    .map(|l| l.iter().filter_map(Value::as_u64).collect())
                    .unwrap_or_default();
                let boxes: Vec<AnyElement> = labels
                    .iter()
                    .enumerate()
                    .map(|(i, label)| {
                        let target = id.to_owned();
                        let now = chosen.clone();
                        Checkbox::new(SharedString::from(format!("w-multi{i}-{id}")))
                            .checked(chosen.contains(&(i as u64)))
                            .label(label.clone())
                            .disabled(disabled)
                            .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                let mut next: Vec<u64> = now.iter().copied().filter(|x| *x != i as u64).collect();
                                if *on {
                                    next.push(i as u64);
                                    next.sort_unstable();
                                }
                                let mut patch = Map::new();
                                patch.insert("index".into(), json!(next));
                                this.widget_set(&target, patch, cx);
                            }))
                            .into_any_element()
                    })
                    .collect();
                labelled(div().flex().flex_col().gap(px(4.)).children(boxes).into_any_element())
            }
            "ButtonModel" => {
                let target = id.to_owned();
                let tooltip = model.text("tooltip");
                Button::new(key("button"))
                    .label(if description.is_empty() { "Button".to_owned() } else { description.clone() })
                    .when(model.text("button_style") == "primary" || model.text("button_style") == "info", |b| b.primary())
                    .when(model.text("button_style") == "danger", |b| b.danger())
                    .when(!matches!(model.text("button_style").as_str(), "primary" | "info" | "danger"), |b| b.outline())
                    .small()
                    .disabled(disabled)
                    .when(!tooltip.is_empty(), |b| b.tooltip(tooltip))
                    .on_click(cx.listener(move |this, _, _, _| this.widget_click(&target)))
                    .into_any_element()
            }
            "LabelModel" => div().text_size(px(13.)).child(model.value_text()).into_any_element(),
            "HTMLModel" | "HTMLMathModel" => labelled(self.html_element(&format!("w:{id}"), &model.value_text(), width, cx)),
            "IntProgressModel" | "FloatProgressModel" => {
                let (min, max, value) = (model.number("min"), model.number("max"), model.number("value"));
                let fraction = if max > min { ((value - min) / (max - min)).clamp(0., 1.) } else { 0. };
                let tone = match model.text("bar_style").as_str() {
                    "success" => Tone::Success,
                    "warning" => Tone::Warning,
                    "danger" => Tone::Danger,
                    _ => Tone::Accent,
                };
                labelled(div().w(px(240.)).child(Progress::new(fraction as f32).tone(tone).height(px(8.))).into_any_element())
            }
            "ImageModel" => {
                let image = model.image.clone().unwrap_or_else(|| model.buffers.get("value").and_then(|bytes| decode_bytes(bytes)));
                match image {
                    Some(image) => {
                        let size = image.size(0);
                        let w = model.text("width").trim_end_matches("px").parse::<f32>().unwrap_or(size.width.0 as f32);
                        let h = w * size.height.0 as f32 / size.width.0.max(1) as f32;
                        let scale = (f32::from(width) / w).min(1.);
                        img(ImageSource::Render(image)).w(px(w * scale)).h(px(h * scale)).into_any_element()
                    }
                    None => div().into_any_element(),
                }
            }
            "OutputModel" => {
                let outputs: Vec<AnyElement> = model
                    .outputs
                    .iter()
                    .enumerate()
                    .map(|(i, output)| self.output_element(&format!("w:{id}"), i, output, width, c, cx))
                    .collect();
                div().flex().flex_col().gap(px(6.)).children(outputs).into_any_element()
            }
            _ => {
                let module = model.state.get("_model_module").and_then(Value::as_str).unwrap_or("");
                let text = if module.starts_with("@jupyter-widgets/") {
                    format!("The {} widget isn’t drawn here yet.", name.trim_end_matches("Model"))
                } else {
                    format!("This widget ({module}) needs its own JavaScript, which notebooks here don’t run yet.")
                };
                div().text_size(px(12.)).text_color(c.muted_foreground).child(text).into_any_element()
            }
        }
    }
}

/// An Image widget's bytes (PNG, JPEG, GIF), decoded for drawing.
fn decode_bytes(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let image = image::load_from_memory(bytes).ok()?;
    let mut frame = image.to_rgba8();
    for pixel in frame.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(frame)])))
}
