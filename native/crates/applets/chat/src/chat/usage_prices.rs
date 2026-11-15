//! Custom model prices (T3 Code's `UsagePriceOverrides`,
//! `usagePriceTable.ts` and `usagePriceForm.ts` at 67eebaca2; behaviour
//! only): a row per model with its own price per million tokens, or a
//! model to "Map to" (counted and priced as that one). Blank cache prices
//! take the input rate; blank everything is automatic (LiteLLM's table).
//! Saved to `usage/prices.json` in the support folder; the page then reads
//! the window again. One Mac here, so T3's per-environment "Apply to" and
//! its Mixed/Unavailable cells don't apply.

use chat_model::usage::pricing::PriceOverride;
use chat_runtime::usage::Prices;
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::collections::BTreeMap;
use ui::{InputState, StyledExt as _};

struct Row {
    id: usize,
    model: Entity<InputState>,
    alias: Entity<InputState>,
    input: Entity<InputState>,
    output: Entity<InputState>,
    read: Entity<InputState>,
    write: Entity<InputState>,
    removed: bool,
}

pub struct PriceDialog {
    rows: Vec<Row>,
    next: usize,
    /// Each row's problem, by row id.
    pub errors: BTreeMap<usize, String>,
    error: Option<String>,
    focus_handle: FocusHandle,
}

thread_local! {
    static CURRENT: std::cell::RefCell<Option<WeakEntity<PriceDialog>>> = const { std::cell::RefCell::new(None) };
}

/// The open dialog, for the checks.
pub fn current() -> Option<Entity<PriceDialog>> {
    CURRENT.with(|c| c.borrow().as_ref().and_then(WeakEntity::upgrade))
}

fn support() -> std::path::PathBuf {
    crate::vaults::support_dir().map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

/// A price as the form writes it: "2", "0.5", "" (`usagePriceForm`).
fn written(value: Option<f64>) -> String {
    value.map(|v| format!("{v}")).unwrap_or_default()
}

/// `parseUsagePriceForm`'s numbers: plain or exponent, a comma for the point, never negative.
pub fn parse_price(raw: &str) -> Result<Option<f64>, ()> {
    let raw = raw.trim().replacen(',', ".", 1);
    if raw.is_empty() {
        return Ok(None);
    }
    let lower = raw.to_ascii_lowercase();
    let (mantissa, exponent) = lower.split_once('e').map_or((lower.as_str(), None), |(m, e)| (m, Some(e)));
    let digits_ok = !mantissa.is_empty()
        && mantissa != "."
        && mantissa.chars().all(|c| c.is_ascii_digit() || c == '.')
        && mantissa.matches('.').count() <= 1;
    let exponent_ok = exponent.is_none_or(|e| {
        let e = e.strip_prefix(['+', '-']).unwrap_or(e);
        !e.is_empty() && e.chars().all(|c| c.is_ascii_digit())
    });
    match raw.parse::<f64>() {
        Ok(v) if digits_ok && exponent_ok && v.is_finite() && v >= 0. => Ok(Some(v)),
        _ => Err(()),
    }
}

/// What a row asks for, checked (`usagePriceTableChanges`, one Mac).
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Price(String, PriceOverride),
    Alias(String, String),
}

/// The rows as entered: (model, map to, input, output, cache read, cache write).
pub type Entered = (String, String, String, String, String, String);

/// Checks every row and gives the prices to save, or each row's problem.
pub fn changes(rows: &[(usize, Entered)]) -> Result<Prices, BTreeMap<usize, String>> {
    let mut prices = Prices::default();
    let mut errors = BTreeMap::new();
    for (id, (model, alias, input, output, read, write)) in rows {
        let (model, alias) = (model.trim(), alias.trim());
        let blank = [input, output, read, write].iter().all(|v| v.trim().is_empty());
        if model.is_empty() {
            if !(alias.is_empty() && blank) {
                errors.insert(*id, "Enter a model ID.".to_owned());
            }
            continue;
        }
        if !alias.is_empty() {
            if alias == model {
                errors.insert(*id, "Map to a different model.".to_owned());
            } else {
                prices.aliases.insert(model.to_owned(), alias.to_owned());
            }
            continue;
        }
        if blank {
            // Automatic: no custom price.
            continue;
        }
        let parsed: Vec<Result<Option<f64>, ()>> = [input, output, read, write].iter().map(|v| parse_price(v)).collect();
        if parsed.iter().any(Result::is_err) {
            errors.insert(*id, "Use non-negative numbers for prices.".to_owned());
            continue;
        }
        let [input, output, read, write]: [Option<f64>; 4] = std::array::from_fn(|i| parsed[i].clone().unwrap());
        let (Some(input), Some(output)) = (input, output) else {
            errors.insert(*id, format!("{} is required.", if input.is_none() { "Input" } else { "Output" }));
            continue;
        };
        prices.prices.insert(
            model.to_owned(),
            PriceOverride {
                input_cost_per_million_tokens: input,
                output_cost_per_million_tokens: output,
                cache_read_cost_per_million_tokens: read,
                cache_write_cost_per_million_tokens: write,
            },
        );
    }
    // The saved mappings mustn't loop.
    for (id, (model, ..)) in rows {
        let mut at = model.trim().to_owned();
        let mut seen = std::collections::HashSet::new();
        while let Some(next) = prices.aliases.get(&at) {
            if !seen.insert(at.clone()) {
                errors.insert(*id, "Model mappings cannot form a cycle.".to_owned());
                break;
            }
            at = next.clone();
        }
    }
    if errors.is_empty() { Ok(prices) } else { Err(errors) }
}

/// Opens the dialog, with a row for `model` (from a model's "Set price").
pub fn open(model: Option<String>, window: &mut Window, cx: &mut App) {
    let saved = Prices::load(&support());
    let dialog = cx.new(|cx| {
        let mut dialog = PriceDialog { rows: Vec::new(), next: 0, errors: BTreeMap::new(), error: None, focus_handle: cx.focus_handle() };
        let mut models: Vec<String> = saved.prices.keys().chain(saved.aliases.keys()).cloned().collect();
        models.sort();
        models.dedup();
        for m in &models {
            let price = saved.prices.get(m);
            dialog.add(m, saved.aliases.get(m).map(String::as_str).unwrap_or(""), price, window, cx);
        }
        match model {
            Some(m) if !models.contains(&m) => dialog.add(&m, "", None, window, cx),
            None if models.is_empty() => dialog.add("", "", None, window, cx),
            _ => {}
        }
        dialog
    });
    CURRENT.with(|c| *c.borrow_mut() = Some(dialog.downgrade()));
    let view = dialog.clone();
    ::ui::open_dialog(window, cx, move |_, _| ::ui::Dialog::new("chat-usage-prices").bare(px(0.)).width(px(860.)).child(view.clone()));
    let handle = dialog.read(cx).focus_handle.clone();
    handle.focus(window, cx);
}

impl PriceDialog {
    fn add(&mut self, model: &str, alias: &str, price: Option<&PriceOverride>, window: &mut Window, cx: &mut Context<Self>) {
        let field = |placeholder: &str, value: String, window: &mut Window, cx: &mut Context<Self>| {
            let placeholder = placeholder.to_owned();
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(value))
        };
        let row = Row {
            id: self.next,
            model: field("Model ID", model.to_owned(), window, cx),
            alias: field("None", alias.to_owned(), window, cx),
            input: field(
                if price.is_some() { "0.00" } else { "Automatic" },
                written(price.map(|p| p.input_cost_per_million_tokens)),
                window,
                cx,
            ),
            output: field(
                if price.is_some() { "0.00" } else { "Automatic" },
                written(price.map(|p| p.output_cost_per_million_tokens)),
                window,
                cx,
            ),
            read: field(
                if price.is_some() { "Input rate" } else { "Automatic" },
                written(price.and_then(|p| p.cache_read_cost_per_million_tokens)),
                window,
                cx,
            ),
            write: field(
                if price.is_some() { "Input rate" } else { "Automatic" },
                written(price.and_then(|p| p.cache_write_cost_per_million_tokens)),
                window,
                cx,
            ),
            removed: false,
        };
        self.next += 1;
        self.rows.push(row);
    }

    /// The rows as entered (for the checks too).
    pub fn entered(&self, cx: &App) -> Vec<(usize, Entered)> {
        let v = |s: &Entity<InputState>| s.read(cx).value().to_string();
        self.rows
            .iter()
            .filter(|r| !r.removed)
            .map(|r| (r.id, (v(&r.model), v(&r.alias), v(&r.input), v(&r.output), v(&r.read), v(&r.write))))
            .collect()
    }

    /// Sets a row's fields (the checks type through this).
    pub fn fill(&mut self, row: usize, values: [&str; 6], window: &mut Window, cx: &mut Context<Self>) {
        if let Some(r) = self.rows.get(row) {
            for (state, value) in [&r.model, &r.alias, &r.input, &r.output, &r.read, &r.write].into_iter().zip(values) {
                let value = value.to_owned();
                state.update(cx, |s, cx| s.set_value(value, window, cx));
            }
        }
    }

    pub fn add_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add("", "", None, window, cx);
        cx.notify();
    }

    /// Saves, closes, and has the page read again; or shows each row's problem.
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match changes(&self.entered(cx)) {
            Ok(prices) => {
                if let Err(error) = prices.save(&support()) {
                    self.error = Some(format!("Couldn’t save: {error}"));
                    cx.notify();
                    return false;
                }
                self.errors.clear();
                ::ui::close_dialog(window, cx);
                if let Some(page) = super::usage_page::current(cx) {
                    page.update(cx, |page, cx| page.refresh(cx));
                }
                true
            }
            Err(errors) => {
                self.errors = errors;
                cx.notify();
                false
            }
        }
    }
}

impl Render for PriceDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *::ui::colors(cx);
        let small = |t: &str| div().text_style(::ui::Type::Small).text_color(pal.muted_foreground).child(t.to_owned());
        let head = div()
            .flex()
            .gap(px(8.))
            .px(px(4.))
            .child(small("Model ID").flex_1())
            .child(small("Map to").w(px(150.)))
            .child(small("Input").w(px(84.)))
            .child(small("Output").w(px(84.)))
            .child(small("Cache read").w(px(84.)))
            .child(small("Cache write").w(px(84.)))
            .child(div().w(px(28.)));
        let mut rows = div().flex().flex_col().gap(px(8.));
        for (index, row) in self.rows.iter().enumerate().filter(|(_, r)| !r.removed) {
            let error = self.errors.get(&row.id).cloned();
            let id = row.id;
            rows = rows.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().min_w_0().child(::ui::TextField::new(&row.model).invalid(error.is_some())))
                            .child(div().w(px(150.)).child(::ui::TextField::new(&row.alias)))
                            .child(div().w(px(84.)).child(::ui::TextField::new(&row.input)))
                            .child(div().w(px(84.)).child(::ui::TextField::new(&row.output)))
                            .child(div().w(px(84.)).child(::ui::TextField::new(&row.read)))
                            .child(div().w(px(84.)).child(::ui::TextField::new(&row.write)))
                            .child(
                                ::ui::Button::new(SharedString::from(format!("chat-usage-price-remove-{index}")))
                                    .icon("trash-2")
                                    .quiet()
                                    .small()
                                    .tooltip("Remove")
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        if let Some(r) = this.rows.iter_mut().find(|r| r.id == id) {
                                            r.removed = true;
                                        }
                                        this.errors.remove(&id);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .when_some(error, |d, e| d.child(div().text_style(::ui::Type::Small).text_color(pal.danger).child(e))),
            );
        }
        div()
            .id("chat-usage-prices-dialog")
            .track_focus(&self.focus_handle)
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(24.))
            .max_h(px(640.))
            .font_family(::ui::FONT)
            .child(div().flex().flex_col().gap(px(4.)).child(div().text_style(::ui::Type::Heading).child("Custom model prices")).child(small("Per million tokens. Blank cache prices use the input rate; a row left blank uses the public price. “Map to” counts a model as another and prices it there.")))
            .child(head)
            .child(div().id("chat-usage-prices-rows").flex_1().min_h_0().overflow_y_scroll().child(rows))
            .when_some(self.error.clone(), |d, e| d.child(div().text_style(::ui::Type::Small).text_color(pal.danger).child(e)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(::ui::Button::new("chat-usage-price-add").icon("plus").label("Add model").ghost().small().on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.add_row(window, cx))))
                    .child(div().flex_1())
                    .child(::ui::Button::new("chat-usage-price-discard").label("Discard").outline().small().on_click(|_, window, cx| ::ui::close_dialog(window, cx)))
                    .child(div().relative().child(::ui::Button::new("chat-usage-price-save").label("Save changes").primary().small().on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.save(window, cx);
                    }))).child(super::pane::probe::probe("chat-usage-price-save"))),
            )
    }
}

#[cfg(test)]
mod tests {
    // T3's `usagePriceForm.test.ts` and `usagePriceTable.test.ts`, one Mac.
    use super::{Entered, PriceOverride, changes, parse_price};

    fn row(id: usize, v: [&str; 6]) -> (usize, Entered) {
        (id, (v[0].into(), v[1].into(), v[2].into(), v[3].into(), v[4].into(), v[5].into()))
    }

    #[test]
    fn prices_parse_like_t3s_form() {
        assert_eq!(parse_price(" 2.5 "), Ok(Some(2.5)));
        assert_eq!(parse_price("0,5"), Ok(Some(0.5)));
        assert_eq!(parse_price("1e-3"), Ok(Some(0.001)));
        assert_eq!(parse_price(".5"), Ok(Some(0.5)));
        assert_eq!(parse_price(""), Ok(None));
        assert!(parse_price("-1").is_err() && parse_price("abc").is_err() && parse_price("1e").is_err() && parse_price("inf").is_err());
    }

    #[test]
    fn rows_become_prices_mappings_or_problems() {
        let saved = changes(&[
            row(0, ["gpt-x", "", "2", "8", "", "0.5"]),
            row(1, ["preview", "gpt-x", "", "", "", ""]),
            row(2, ["", "", "", "", "", ""]),
            row(3, ["auto", "", "", "", "", ""]),
        ])
        .unwrap();
        assert_eq!(
            saved.prices["gpt-x"],
            PriceOverride {
                input_cost_per_million_tokens: 2.,
                output_cost_per_million_tokens: 8.,
                cache_read_cost_per_million_tokens: None,
                cache_write_cost_per_million_tokens: Some(0.5)
            }
        );
        assert_eq!((saved.aliases["preview"].as_str(), saved.prices.len(), saved.aliases.len()), ("gpt-x", 1, 1));
        let problems = changes(&[
            row(0, ["", "x", "", "", "", ""]),
            row(1, ["m", "m", "", "", "", ""]),
            row(2, ["n", "", "2", "", "", ""]),
            row(3, ["o", "", "-2", "1", "", ""]),
            row(4, ["a", "b", "", "", "", ""]),
            row(5, ["b", "a", "", "", "", ""]),
        ])
        .unwrap_err();
        assert_eq!(problems[&0], "Enter a model ID.");
        assert_eq!(problems[&1], "Map to a different model.");
        assert_eq!(problems[&2], "Output is required.");
        assert_eq!(problems[&3], "Use non-negative numbers for prices.");
        assert_eq!(
            (problems[&4].as_str(), problems[&5].as_str()),
            ("Model mappings cannot form a cycle.", "Model mappings cannot form a cycle.")
        );
    }
}
